#!/usr/bin/env python3
"""通过 GitHub API 推送本地 HEAD（当 github.com 智能 HTTP 被代理拦截时使用）。

用法：
    export GITHUB_TOKEN=<your token>
    python3 scripts/push_api.py

原理：把本地最新提交的 tree / parent / 作者 / 提交信息原样发给 GitHub，
让 API 生成的提交 SHA 与本地完全一致；再把远端 main 快进到该 SHA。
因此本地与远端永远同 SHA，后续正常 git 操作不受影响。

不会把令牌写进任何文件；只从环境变量 GITHUB_TOKEN 读取。
"""
import datetime
import json
import os
import re
import subprocess
import sys
from pathlib import Path

try:
    import requests
except ImportError:
    sys.exit("需要 requests：pip install requests")

ROOT = Path(__file__).resolve().parent.parent
REPO = os.environ.get("FORGE_REPO", "ysanyu/forge-ai-workbench")
BRANCH = os.environ.get("FORGE_BRANCH", "main")
TOKEN = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
if not TOKEN:
    sys.exit("请先设置环境变量 GITHUB_TOKEN（或 GH_TOKEN）")

API = "https://api.github.com"
session = requests.Session()
session.headers.update({
    "Authorization": f"Bearer {TOKEN}",
    "Accept": "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
})


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def git_who(kind, header):
    m = re.search(rf"^{kind} (.+) <(.+)> (\d+) ([+-]\d{{4}})$", header, re.M)
    if not m:
        sys.exit(f"无法解析提交里的 {kind} 行")
    name, email, ts, tz = m.groups()
    sign = 1 if tz[0] == "+" else -1
    offset = datetime.timedelta(hours=int(tz[1:3]) * sign, minutes=int(tz[3:5]) * sign)
    iso = datetime.datetime.fromtimestamp(int(ts), datetime.timezone(offset)).isoformat()
    return {"name": name, "email": email, "date": iso}


def ensure_objects(tree_sha):
    """把本地提交引用的 blob / tree 对象补传到远端（同名对象幂等）。"""
    lines = subprocess.check_output(
        ["git", "ls-tree", tree_sha], cwd=ROOT, text=True
    ).splitlines()
    entries = []
    for line in lines:
        meta, name = line.split("\t", 1)
        mode, kind, sha = meta.split()
        if kind == "tree":
            ensure_objects(sha)
        else:
            content = subprocess.check_output(
                ["git", "cat-file", "blob", sha], cwd=ROOT
            )
            import base64
            r = session.post(f"{API}/repos/{REPO}/git/blobs", json={
                "content": base64.b64encode(content).decode("ascii"),
                "encoding": "base64",
            }, timeout=60)
            if r.status_code >= 400:
                sys.exit(f"上传 blob 失败（{name}）：HTTP {r.status_code} {r.text[:200]}")
        entries.append({"path": name, "mode": mode[:6], "type": kind, "sha": sha})
    r = session.post(f"{API}/repos/{REPO}/git/trees", json={"tree": entries}, timeout=60)
    if r.status_code >= 400:
        sys.exit(f"上传 tree 失败：HTTP {r.status_code} {r.text[:200]}")
    if r.json()["sha"] != tree_sha:
        sys.exit(f"tree SHA 不一致：本地 {tree_sha} / 远端 {r.json()['sha']}")


def main():
    local_sha = git("rev-parse", "HEAD")
    # 不能 strip：提交正文末尾的换行也是 SHA 的一部分
    raw = subprocess.check_output(
        ["git", "cat-file", "commit", local_sha], cwd=ROOT, text=True
    )
    header, message = raw.split("\n\n", 1)
    tree = re.search(r"^tree (\w+)$", header, re.M).group(1)
    parents = re.findall(r"^parent (\w+)$", header, re.M)

    r = session.get(f"{API}/repos/{REPO}/git/ref/heads/{BRANCH}", timeout=30)
    if r.status_code == 200:
        remote_sha = r.json()["object"]["sha"]
        if remote_sha == local_sha:
            print(f"已是最新：{local_sha}")
            return
        if remote_sha not in parents:
            sys.exit(f"远端 {remote_sha[:8]} 不是本地提交的父提交，拒绝覆盖历史；请先同步")
    elif r.status_code in (404, 409):
        remote_sha, parents = None, []
    else:
        sys.exit(f"查询远端 ref 失败：HTTP {r.status_code} {r.text[:200]}")

    ensure_objects(tree)

    payload = {
        "message": message,
        "tree": tree,
        "parents": parents,
        "author": git_who("author", header),
        "committer": git_who("committer", header),
    }
    r = session.post(f"{API}/repos/{REPO}/git/commits", json=payload, timeout=60)
    if r.status_code >= 400:
        sys.exit(f"创建远端提交失败：HTTP {r.status_code} {r.text[:300]}")
    remote_commit = r.json()["sha"]
    if remote_commit != local_sha:
        sys.exit(f"提交 SHA 不一致（本地 {local_sha} / 远端 {remote_commit}），已停止")

    body = {"sha": local_sha}
    if remote_sha is None:
        r = session.post(f"{API}/repos/{REPO}/git/refs", json={
            "ref": f"refs/heads/{BRANCH}", "sha": local_sha}, timeout=60)
    else:
        r = session.patch(f"{API}/repos/{REPO}/git/refs/heads/{BRANCH}",
                          json=body, timeout=60)
    if r.status_code >= 400:
        sys.exit(f"更新远端 ref 失败：HTTP {r.status_code} {r.text[:300]}")
    print(f"✓ 已推送 {local_sha} → {REPO}:{BRANCH}")


if __name__ == "__main__":
    main()
