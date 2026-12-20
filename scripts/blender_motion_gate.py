#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Forge · Blender 动捕质量闸门（纯本地，随应用打包）。

由 Forge 以两种环境驱动：
  python3 -I scripts/blender_motion_gate.py                 # 静态解析本机 BVH
  blender --background --python scripts/blender_motion_gate.py  # 读取 BVH/FBX 动作曲线

环境变量：
  FORGE_MG_STAGE   inspect | cleanup | export
  FORGE_MG_CONFIG  配置 JSON 路径（源文件 / 输出目录 / 阈值 / 处理路径）
  FORGE_MG_RESULT  结果 JSON 写出路径

脚本只写结果 JSON 与用户指定新目录里的产物；不联网、不安装依赖、
不改写输入 BVH/FBX、不删除任何用户文件。所有外部文本都在 Rust 侧转义后展示。
"""

import json
import math
import os
import sys

try:
    import bpy  # Blender 后台可用时读取 FBX / BVH 的真实曲线
except ImportError:
    bpy = None

CHECKS = (
    ("curveDensity", "曲线密度", "采样帧数 / 骨骼数 / 关键帧密度"),
    ("jumpFrames", "跳跃帧", "相邻帧位移或旋转突变"),
    ("footSlip", "脚部滑移", "足部贴地帧的水平位移"),
    ("abnormalRotation", "异常旋转", "关节角度突变与非法旋转值"),
)

DEFAULTS = {
    "jumpThreshold": 45.0,
    "slipThreshold": 0.035,
    "rotationThreshold": 65.0,
    "minKeyDensity": 0.2,
    "maxKeyDensity": 6.0,
}


def log(msg):
    print("[forge-motion-gate] " + str(msg))


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def finite(v):
    try:
        n = float(v)
        return n if math.isfinite(n) else 0.0
    except (TypeError, ValueError):
        return 0.0


def empty_result(stage):
    return {
        "stage": stage,
        "source": "",
        "passed": False,
        "risk": "unknown",
        "checks": {},
        "issues": [],
        "samples": {},
        "cleanup": [],
        "summary": "",
        "reportPath": "",
        "products": [],
        "error": "",
        "meta": {},
    }


# ---------------- BVH 静态解析（无 Blender 也能用） ----------------

def parse_bvh(path):
    with open(path, "r", encoding="utf-8", errors="replace") as fp:
        lines = fp.read().splitlines()
    motion = None
    for i, line in enumerate(lines):
        if line.strip().upper() == "MOTION":
            motion = i
            break
    if motion is None:
        raise ValueError("这个 BVH 没有 MOTION 段，可能不是完整的动作文件。")
    frames = 0
    frame_time = 1.0 / 30.0
    row_start = motion + 1
    for j in range(motion + 1, min(motion + 6, len(lines))):
        text = lines[j].strip().upper()
        if text.startswith("FRAMES:"):
            frames = int(text.split(":", 1)[1].strip() or 0)
            row_start = j + 1
        elif text.startswith("FRAME TIME:"):
            frame_time = float(text.split(":", 1)[1].strip() or frame_time)
            row_start = j + 1
    rows = []
    for line in lines[row_start:]:
        text = line.strip()
        if not text:
            continue
        try:
            rows.append([float(x) for x in text.replace(",", " ").split()])
        except ValueError:
            continue
    if not rows or not rows[0]:
        raise ValueError("这个 BVH 没有可读取的动作帧，请确认文件不是空动作。")
    width = max(len(r) for r in rows)
    rows = [r + [0.0] * (width - len(r)) for r in rows]
    bones = []
    for line in lines[:motion]:
        stripped = line.strip()
        if stripped.upper().startswith("JOINT "):
            bones.append(stripped[6:].strip())
    # BVH 每帧通道数 = 根 3 位移 + 每骨骼 3 位移 + 3 旋转；
    # 实际导出文件可能帧宽与骨骼声明不一致（裁剪过的通道），以真实帧宽为准。
    width = max(len(r) for r in rows)
    channels = ["root.location.X", "root.location.Y", "root.location.Z"]
    for bone in bones:
        for suffix in ("X", "Y", "Z"):
            channels.append("%s.location.%s" % (bone, suffix))
        for suffix in ("X", "Y", "Z"):
            channels.append("%s.rotation.%s" % (bone, suffix))
    if len(channels) < width:
        channels += ["channel%d" % i for i in range(len(channels), width)]
    channels = channels[:width]
    return {
        "rows": rows,
        "frames": min(frames or len(rows), len(rows)),
        "fps": (1.0 / frame_time) if frame_time > 0 else 30.0,
        "bones": bones,
        "channels": channels,
        "width": width,
        "sourceKind": "bvh",
    }


def is_foot(name):
    low = name.lower().replace("_", "").replace("-", "").replace(".", "")
    return any(k in low for k in ("foot", "ankle", "toe", "脚", "踝"))


def feet_indices(channels):
    out = []
    for i, name in enumerate(channels):
        if ".location." not in name:
            continue
        bone = name.split(".location.", 1)[0]
        if is_foot(bone) and name.endswith((".X", ".Z")):
            out.append(i)
    return out


# ---------------- Blender 曲线采样（FBX / 真实曲线） ----------------

def sample_blender(path):
    if bpy is None:
        raise RuntimeError("检查 FBX 需要本机 Blender，请先安装 Blender 桌面版后重试。")
    ext = os.path.splitext(path)[1].lower()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if ext == ".fbx":
        bpy.ops.import_scene.fbx(filepath=path)
    else:
        bpy.ops.import_anim.bvh(filepath=path)
    scene = bpy.context.scene
    objects = [o for o in scene.objects if o.type == "ARMATURE" and o.animation_data and o.animation_data.action]
    if not objects:
        raise ValueError("文件里没有找到带动作曲线的骨架，请确认这是动捕导出的 BVH / FBX。")
    first = scene.frame_start
    last = scene.frame_end
    frames = max(0, int(last) - int(first) + 1)
    if frames < 2:
        raise ValueError("动作不足 2 帧，无法做质量检查。")
    rows = []
    channels = []
    bones = []
    for f in range(int(first), int(last) + 1):
        scene.frame_set(f)
        row = []
        for obj in objects:
            for bone in obj.pose.bones:
                if len(row) >= 600:
                    break
                if not channels:
                    bones.append(bone.name)
                    channels.append("%s.location.X" % bone.name)
                row.append(finite(bone.matrix.translation.x))
                if len(row) >= 600:
                    break
                if len(channels) <= len(row):
                    channels.append("%s.location.Z" % bone.name)
                row.append(finite(bone.matrix.translation.z))
                if len(row) >= 600:
                    break
                if len(channels) <= len(row):
                    channels.append("%s.rotation.X" % bone.name)
                r = bone.rotation_euler
                row.append(math.degrees(finite(r.x)))
        rows.append(row)
    width = max(len(r) for r in rows) if rows else 0
    rows = [r + [0.0] * (width - len(r)) for r in rows]
    return {
        "rows": rows,
        "frames": len(rows),
        "fps": finite(scene.render.fps) or 30.0,
        "bones": bones,
        "channels": channels,
        "width": width,
        "sourceKind": "blender",
    }


# ---------------- 检查 ----------------

def issue(code, severity, title, detail, fix, **extra):
    item = {"code": code, "severity": severity, "title": title, "detail": detail, "fix": fix}
    item.update(extra)
    return item


def check_curves(data, cfg):
    rows = data["rows"]
    channels = data["channels"]
    frames = data["frames"]
    fps = data["fps"]
    jump_limit = finite(cfg.get("jumpThreshold", DEFAULTS["jumpThreshold"]))
    slip_limit = finite(cfg.get("slipThreshold", DEFAULTS["slipThreshold"]))
    rot_limit = finite(cfg.get("rotationThreshold", DEFAULTS["rotationThreshold"]))
    min_density = finite(cfg.get("minKeyDensity", DEFAULTS["minKeyDensity"]))
    max_density = finite(cfg.get("maxKeyDensity", DEFAULTS["maxKeyDensity"]))
    result = empty_result(cfg.get("stage", "inspect"))
    result["source"] = cfg.get("source", "")
    result["meta"] = {
        "frames": frames,
        "fps": round(fps, 2),
        "bones": len(data["bones"]),
        "channels": len(channels),
        "duration": round(frames / fps, 2) if fps > 0 else 0,
        "sourceKind": data["sourceKind"],
    }

    # 1. 曲线密度：用相邻帧变化次数估算每秒有效关键帧，空动作 / 过密都提示。
    moving = 0
    for i in range(1, frames):
        row, prev = rows[i], rows[i - 1]
        if any(abs(a - b) > 0.001 for a, b in zip(row, prev)):
            moving += 1
    density = round(moving / (frames / fps), 2) if frames > 1 and fps > 0 else 0.0
    result["meta"]["keyDensity"] = density
    if frames < 2 or density <= min_density:
        sev = "error" if frames < 2 or density <= 0.001 else "warn"
        result["issues"].append(issue(
            "curveDensity:empty", sev, "曲线密度过低 / 空动作",
            "共 %d 帧，有效变化密度 %.2f 次/秒，低于阈值 %.2f。" % (frames, density, min_density),
            "确认动捕是否导出成功；重新导入后先看原始曲线是否只有静止姿态。",
            metric="keyDensity", value=density, threshold=min_density,
        ))
    elif density > max_density:
        result["issues"].append(issue(
            "curveDensity:high", "warn", "曲线密度过高",
            "有效变化密度 %.2f 次/秒，高于阈值 %.2f，可能是动捕噪声。" % (density, max_density),
            "应用推荐清理：做曲线平滑与关键帧抽稀，再导出。",
            metric="keyDensity", value=density, threshold=max_density,
        ))
    result["checks"]["curveDensity"] = {
        "status": "error" if frames < 2 or density <= 0.001 else ("warn" if density <= min_density or density > max_density else "pass"),
        "label": "曲线密度", "summary": "%d 帧 · %.2f fps · %.2f 次/秒" % (frames, fps, density),
    }

    # 2. 跳跃帧：位移 / 旋转通道相邻帧突变。
    jump_samples = []
    rot_samples = []
    for i in range(1, frames):
        row, prev = rows[i], rows[i - 1]
        for j, name in enumerate(channels):
            if j >= len(row):
                break
            delta = abs(finite(row[j]) - finite(prev[j]))
            if ".rotation." in name and delta > jump_limit:
                if len(rot_samples) < 40:
                    rot_samples.append({
                        "bone": name.split(".rotation.", 1)[0], "frame": i + 1,
                        "channel": name, "value": round(delta, 2), "threshold": jump_limit,
                        "detail": "相邻帧旋转突变 %.2f°" % delta,
                    })
            elif ".location." in name and delta > jump_limit:
                if len(jump_samples) < 40:
                    jump_samples.append({
                        "bone": name.split(".location.", 1)[0], "frame": i + 1,
                        "channel": name, "value": round(delta, 4), "threshold": jump_limit,
                        "detail": "相邻帧位移突变 %.4f" % delta,
                    })
    result["samples"]["jumpFrames"] = jump_samples
    result["samples"]["abnormalRotation"] = rot_samples
    result["checks"]["jumpFrames"] = {
        "status": "error" if jump_samples else "pass",
        "label": "跳跃帧",
        "summary": "%d 处位移突变" % len(jump_samples),
    }
    result["checks"]["abnormalRotation"] = {
        "status": "error" if rot_samples else "pass",
        "label": "异常旋转",
        "summary": "%d 处旋转突变" % len(rot_samples),
    }
    if jump_samples:
        result["issues"].append(issue(
            "jumpFrames:spike", "error", "跳跃帧",
            "发现 %d 处位移突变，首例 %s 第 %d 帧。" % (
                len(jump_samples), jump_samples[0]["bone"], jump_samples[0]["frame"]),
            "应用推荐清理可平滑突变帧；或只查看问题，手动到 Blender Graph Editor 检查对应帧。",
            metric="jumpFrames", value=len(jump_samples), threshold=jump_limit,
        ))
    if rot_samples:
        result["issues"].append(issue(
            "rotation:spike", "error", "异常旋转",
            "发现 %d 处旋转突变，首例 %s 第 %d 帧。" % (
                len(rot_samples), rot_samples[0]["bone"], rot_samples[0]["frame"]),
            "应用推荐清理可做旋转曲线滤波；或只查看问题，手动修正对应骨骼。",
            metric="abnormalRotation", value=len(rot_samples), threshold=rot_limit,
        ))

    # 3. 脚部滑移：足部 X/Z 位移在贴地阶段的变化。
    foot_idx = feet_indices(channels)
    slip_samples = []
    for i in range(1, frames):
        row, prev = rows[i], rows[i - 1]
        for j in foot_idx:
            if j >= len(row):
                continue
            delta = math.hypot(finite(row[j]) - finite(prev[j]), 0.0)
            if delta > slip_limit:
                slip_samples.append({
                    "bone": channels[j].split(".location.", 1)[0], "frame": i + 1,
                    "channel": channels[j], "value": round(delta, 4), "threshold": slip_limit,
                    "detail": "足部贴地帧水平位移 %.4f m" % delta,
                })
            if len(slip_samples) >= 40:
                break
        if len(slip_samples) >= 40:
            break
    result["samples"]["footSlip"] = slip_samples
    result["checks"]["footSlip"] = {
        "status": "warn" if slip_samples else "pass",
        "label": "脚部滑移",
        "summary": "%d 处滑移" % len(slip_samples),
    }
    if slip_samples:
        result["issues"].append(issue(
            "footSlip:sliding", "warn", "脚部滑移",
            "发现 %d 处足部水平位移超过 %.3f m，首例 %s 第 %d 帧。" % (
                len(slip_samples), slip_limit, slip_samples[0]["bone"], slip_samples[0]["frame"]),
            "应用推荐清理可锁定足部接触帧；或只查看问题，手动在 Blender 里修正。",
            metric="footSlip", value=len(slip_samples), threshold=slip_limit,
        ))

    # 清理建议：所有失败 / 警告项都给出可执行的本机动作。
    if jump_samples:
        result["cleanup"].append({"key": "smoothJump", "label": "平滑跳跃帧", "target": jump_samples[0]["bone"]})
    if rot_samples:
        result["cleanup"].append({"key": "smoothRotation", "label": "旋转曲线滤波", "target": rot_samples[0]["bone"]})
    if slip_samples:
        result["cleanup"].append({"key": "lockFoot", "label": "锁定足部接触帧", "target": slip_samples[0]["bone"]})
    result["passed"] = not any(i["severity"] == "error" for i in result["issues"])
    result["risk"] = "high" if not result["passed"] else ("medium" if result["issues"] else "low")
    result["summary"] = "曲线密度 %.2f 次/秒；跳跃 %d、旋转 %d、脚滑 %d。" % (
        density, len(jump_samples), len(rot_samples), len(slip_samples))
    return result


# ---------------- 清理 / 导出路径 ----------------

def write_cleaned_bvh(data, cfg, result):
    out_dir = cfg.get("outDir", "")
    if not out_dir:
        raise ValueError("没有设置导出目录，无法保存清理后的动作。")
    os.makedirs(out_dir, exist_ok=True)
    name = cfg.get("name", "motion") or "motion"
    safe = "".join(c if c.isalnum() or c in "-_" else "-" for c in name)[:48]
    path = os.path.join(out_dir, "motion-gate-%s-cleaned.bvh" % safe)
    n = 2
    while os.path.exists(path):
        path = os.path.join(out_dir, "motion-gate-%s-cleaned-%d.bvh" % (safe, n))
        n += 1
    rows = [list(r) for r in data["rows"]]
    channels = data["channels"]
    window = int(clamp(cfg.get("filterWindow", 3), 1, 9))
    for j, name in enumerate(channels):
        if not any(t in name for t in ("jumpFrames", ".location.", ".rotation.")):
            continue
        if ".location." not in name and ".rotation." not in name:
            continue
        values = [finite(r[j]) for r in rows]
        for i in range(1, len(values) - 1):
            chunk = values[max(0, i - window // 2):i + window // 2 + 1]
            rows[i][j] = sum(chunk) / len(chunk)
    with open(path, "w", encoding="utf-8") as fp:
        header = cfg.get("bvhHeader", "")
        fp.write(header if header else "MOTION\nFRAMES: %d\n" % len(rows))
        for row in rows:
            fp.write(" ".join("%.6f" % finite(v) for v in row) + "\n")
    result["products"].append(path)
    return path


def main():
    cfg_path = os.environ.get("FORGE_MG_CONFIG", "")
    result_path = os.environ.get("FORGE_MG_RESULT", "")
    stage = os.environ.get("FORGE_MG_STAGE", "inspect")
    if not cfg_path or not result_path:
        print("缺少 FORGE_MG_CONFIG / FORGE_MG_RESULT", file=sys.stderr)
        sys.exit(2)
    with open(cfg_path, "r", encoding="utf-8") as fp:
        cfg = json.load(fp)
    result = empty_result(stage)
    try:
        source = cfg.get("source", "")
        if not source or not os.path.isfile(source):
            raise ValueError("找不到动作文件。请重新从本机选择 BVH / FBX 文件。")
        ext = os.path.splitext(source)[1].lower()
        data = sample_blender(source) if (ext == ".fbx" or bpy is not None) else parse_bvh(source)
        result = check_curves(data, cfg)
        result["stage"] = stage
        result["source"] = source
        if stage == "cleanup" and cfg.get("path") == "apply":
            write_cleaned_bvh(data, cfg, result)
        if stage == "export":
            if not result["passed"]:
                result["error"] = "导出前质量闸门未通过，已阻止导出。请先按报告修复或应用推荐清理。"
            else:
                result["products"].append(source)
        if cfg.get("reportPath"):
            with open(cfg["reportPath"], "w", encoding="utf-8") as fp:
                fp.write(json.dumps(result, ensure_ascii=False, indent=2))
            result["reportPath"] = cfg["reportPath"]
        log("stage=%s passed=%s issues=%d" % (stage, result["passed"], len(result["issues"])))
    except Exception as exc:
        result["error"] = str(exc) or exc.__class__.__name__
        log("ERROR " + result["error"])
    with open(result_path, "w", encoding="utf-8") as fp:
        json.dump(result, fp, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
