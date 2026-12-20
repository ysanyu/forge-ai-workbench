#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Forge · Blender 角色资产质量闸门（纯本地）。

目标：在 AI 生成模型进入绑定/交付前，检查拓扑、骨架、权重与形变风险，
输出结构化 JSON + HTML 报告。脚本不联网、不安装依赖、不修改输入文件。

环境变量：
  FORGE_CHAR_QA_CONFIG  配置 JSON 路径
  FORGE_CHAR_QA_RESULT  结果 JSON 输出路径
"""

import json
import math
import os
import sys
from html import escape

try:
    import bpy
except ImportError:
    bpy = None

CHECK_KEYS = ("topology", "symmetry", "skeleton", "weights", "deform")
LABELS = {
    "topology": "网格拓扑与部件结构",
    "symmetry": "左右对称与关键点",
    "skeleton": "骨架命名与层级",
    "weights": "蒙皮权重与归一化",
    "deform": "形变与姿势测试",
}


def log(msg):
    print("FORGE_CHAR_QA " + str(msg), flush=True)


def finite(v, default=0.0):
    try:
        f = float(v)
        return f if math.isfinite(f) else default
    except (TypeError, ValueError):
        return default


def load_config():
    path = os.environ.get("FORGE_CHAR_QA_CONFIG", "")
    if not path or not os.path.isfile(path):
        raise ValueError("缺少配置 JSON 路径")
    with open(path, "r", encoding="utf-8") as fp:
        return json.load(fp)


def write_result(result):
    path = os.environ.get("FORGE_CHAR_QA_RESULT", "")
    if not path:
        raise ValueError("缺少结果 JSON 输出路径")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as fp:
        json.dump(result, fp, ensure_ascii=False, indent=2)


def check(cond, code, severity, title, detail, fix, issues):
    if cond:
        return
    issues.append({
        "code": code,
        "severity": severity,
        "title": title,
        "detail": detail,
        "fix": fix,
    })


def html_report(result, out_path):
    rows = []
    for key in CHECK_KEYS:
        c = result.get("checks", {}).get(key, {})
        rows.append(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>".format(
                escape(LABELS.get(key, key)),
                escape(c.get("status", "unknown")),
                escape(str(c.get("summary", ""))),
                escape(str(c.get("issueCount", 0))),
            )
        )
    issues = []
    for i in result.get("issues", []):
        issues.append(
            "<li><b>[{}] {}</b><div>{}</div><div class='fix'>建议：{}</div></li>".format(
                escape(i.get("severity", "")),
                escape(i.get("title", "")),
                escape(i.get("detail", "")),
                escape(i.get("fix", "")),
            )
        )
    html = """<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>Forge 角色质量报告</title>
<style>body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;background:#11151c;color:#e6e9ef;padding:28px;line-height:1.6}
h1{margin:0 0 8px}.badge{display:inline-block;padding:3px 10px;border-radius:999px;background:#263044}.pass{color:#5ee0a0}.fail{color:#ff6b6b}
table{width:100%;border-collapse:collapse;margin:18px 0}td,th{border:1px solid #273044;padding:9px 12px;text-align:left}
li{margin:10px 0;padding:10px 14px;background:#171d27;border-left:3px solid #ff6b6b;border-radius:6px}.fix{color:#9db4d8}
code{background:#0c1017;padding:2px 5px;border-radius:4px}</style></head><body>
<h1>BLENDER 角色资产质量报告</h1><div class="badge {cls}">{status}</div>
<p>输入：{source}</p><table><thead><tr><th>检查项</th><th>状态</th><th>摘要</th><th>问题数</th></tr></thead><tbody>{rows}</tbody></table>
<h2>问题与修复建议</h2><ul>{issues}</ul></body></html>""".format(
        cls="pass" if result.get("passed") else "fail",
        status="通过" if result.get("passed") else "未通过",
        source=escape(str(result.get("meta", {}).get("source", ""))),
        rows="".join(rows),
        issues="".join(issues) or "<li>未发现问题。</li>",
    )
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, "w", encoding="utf-8") as fp:
        fp.write(html)


def result_template(cfg, source):
    return {
        "stage": "character-qa",
        "createdAt": "",
        "passed": False,
        "error": "",
        "checks": {k: {"status": "skip", "summary": "未执行", "issueCount": 0} for k in CHECK_KEYS},
        "issues": [],
        "reportPath": cfg.get("reportPath", ""),
        "meta": {"source": source, "mode": cfg.get("mode", "check")},
        "elapsedMs": 0,
    }


def static_check(cfg, result):
    """不依赖 Blender 的基础检查：文件存在、扩展名、配置完整性。"""
    source = cfg.get("source", "")
    issues = result["issues"]
    check(bool(source) and os.path.isfile(source), "source-missing", "error",
          "源文件无效", "找不到需要检查的角色模型文件。", "请重新选择本机 .blend / .fbx / .obj 文件。", issues)
    if source:
        ext = os.path.splitext(source)[1].lower()
        check(ext in (".blend", ".fbx", ".obj", ".glb", ".gltf"), "source-format", "error",
              "文件格式不支持", "当前文件：{}".format(ext or "无扩展名"), "请选择 .blend / .fbx / .obj / .glb / .gltf。", issues)
    result["checks"]["topology"] = {"status": "warn" if issues else "pass", "summary": "仅完成文件级检查；需要 Blender 才能检查拓扑", "issueCount": len(issues)}
    return issues


def blender_check(cfg, result):
    """在 Blender 后台执行。失败时保持 warn，不误报通过。"""
    if bpy is None:
        result["checks"]["topology"]["summary"] = "未启用 Blender 深度检查"
        return
    import bmesh
    source = cfg.get("source", "")
    ext = os.path.splitext(source)[1].lower()
    if ext in (".fbx", ".obj", ".glb", ".gltf"):
        try:
            if ext == ".fbx":
                bpy.ops.import_scene.fbx(filepath=source)
            elif ext == ".obj":
                bpy.ops.wm.obj_import(filepath=source)
            else:
                bpy.ops.import_scene.gltf(filepath=source)
        except Exception as exc:
            result["issues"].append({
                "code": "import-failed", "severity": "error", "title": "模型导入 Blender 失败",
                "detail": str(exc), "fix": "确认文件完整，并优先用 .blend 或 .fbx。",
            })
            return
    objects = [o for o in bpy.data.objects if o.type == "MESH"]
    armatures = [o for o in bpy.data.objects if o.type == "ARMATURE"]
    issues = result["issues"]
    mesh_objs = [o for o in objects if not o.name.lower().startswith("eye")]
    verts = sum(len(o.data.vertices) for o in mesh_objs)
    faces = sum(len(o.data.polygons) for o in mesh_objs)
    check(mesh_objs, "mesh-empty", "error", "没有可检查的网格", "场景里没有 MESH 对象。", "请先导入 AI 生成的角色模型。", issues)
    check(verts >= 500, "mesh-lowpoly", "warn", "网格面数偏低", "顶点数：{}".format(verts), "生成模型可能不足以支撑形变，建议重拓扑后再绑定。", issues)

    non_manifold = 0
    loose = 0
    for obj in mesh_objs:
        bm = bmesh.new()
        bm.from_mesh(obj.data)
        non_manifold += sum(1 for e in bm.edges if not e.is_manifold)
        loose += sum(1 for v in bm.verts if not v.link_edges)
        bm.free()
    check(non_manifold == 0, "non-manifold", "error", "存在非流形边", "非流形边数量：{}".format(non_manifold), "先做网格清理 / 重拓扑，不要直接自动绑骨。", issues)
    check(loose == 0, "loose-vertices", "warn", "存在孤立点", "孤立点数量：{}".format(loose), "删除孤立点后重新绑定权重。", issues)
    result["checks"]["topology"] = {
        "status": "fail" if any(i["severity"] == "error" for i in issues) else ("warn" if issues else "pass"),
        "summary": "{} 个网格 / {} 顶点 / {} 面 / {} 非流形边".format(len(mesh_objs), verts, faces, non_manifold),
        "issueCount": len(issues),
    }

    # 左右对称：按世界坐标 x 近似配对顶点；要求达到配置阈值。
    sym_tol = finite(cfg.get("symmetryTolerance", 0.02), 0.02)
    paired = 0
    total = 0
    for obj in mesh_objs:
        coords = [tuple(obj.matrix_world @ v.co) for v in obj.data.vertices]
        for co in coords:
            if abs(co[0]) < sym_tol:
                continue
            total += 1
            mirror = (-co[0], co[1], co[2])
            if any(abs(p[0] - mirror[0]) <= sym_tol and abs(p[1] - mirror[1]) <= sym_tol and abs(p[2] - mirror[2]) <= sym_tol for p in coords):
                paired += 1
    ratio = paired / max(total, 1)
    check(ratio >= finite(cfg.get("minSymmetry", 0.75), 0.75), "asymmetry", "warn", "左右对称性不足",
          "对称匹配率：{:.1%}".format(ratio), "检查参考图是否正侧背齐全；必要时按关键点重新校准模型。", issues)
    result["checks"]["symmetry"] = {"status": "warn" if ratio < 0.75 else "pass", "summary": "对称匹配率 {:.1%}".format(ratio), "issueCount": 1 if ratio < 0.75 else 0}

    # 骨架命名与层级
    expected = [str(x).lower() for x in cfg.get("expectedBones", [])] or [
        "hips", "spine", "chest", "neck", "head", "leftupperarm", "rightupperarm",
        "leftforearm", "rightforearm", "leftthigh", "rightthigh", "leftshin", "rightshin",
    ]
    bones = []
    for arm in armatures:
        bones.extend([b.name.lower().replace("_", "").replace("-", "") for b in arm.data.bones])
    missing = [b for b in expected if not any(b in x for x in bones)]
    check(armatures, "armature-missing", "error", "没有骨架", "场景里没有 ARMATURE 对象。", "先绑定标准人形骨架（Mixamo-like）再检查权重。", issues)
    check(not missing, "bone-naming", "warn", "骨骼命名不完整", "缺少：{}".format(", ".join(missing[:8])), "统一骨骼命名与层级；自动权重依赖稳定的骨骼语义。", issues)
    result["checks"]["skeleton"] = {"status": "fail" if not armatures else ("warn" if missing else "pass"), "summary": "{} 根骨骼，缺失 {} 项约定骨骼".format(len(bones), len(missing)), "issueCount": len(missing) + (1 if not armatures else 0)}

    # 权重检查
    bad_weight = 0
    unweighted = 0
    vgroups = 0
    for obj in mesh_objs:
        vgroups += len(obj.vertex_groups)
        for v in obj.data.vertices:
            total_w = sum(g.weight for g in v.groups)
            if not v.groups:
                unweighted += 1
            elif abs(total_w - 1.0) > 0.05:
                bad_weight += 1
    check(unweighted == 0, "unweighted", "error", "存在未加权顶点", "未加权顶点：{}".format(unweighted), "补全权重后再交付。", issues)
    check(bad_weight == 0, "weight-normalize", "warn", "权重未归一化", "异常顶点：{}".format(bad_weight), "执行 Normalize All，并重点检查肩、胯、肘、膝。", issues)
    result["checks"]["weights"] = {"status": "fail" if unweighted else ("warn" if bad_weight else "pass"), "summary": "{} 个顶点组，未加权 {} 个，异常 {} 个".format(vgroups, unweighted, bad_weight), "issueCount": len(issues)}

    # 形变测试：用几个极端旋转姿势检查顶点是否异常位移（近似体积塌陷/拉丝）。
    poses = [("arm-up", "leftupperarm", 1.2), ("squat", "leftthigh", 0.8), ("head-turn", "neck", 0.7)]
    deform_fail = []
    if armatures:
        arm = armatures[0]
        base = {b.name: tuple(b.matrix_local.translation) for b in arm.data.bones}
        for label, keyword, angle in poses:
            target = next((b for b in arm.data.bones if keyword in b.name.lower()), None)
            if not target:
                continue
            bpy.context.view_layer.objects.active = arm
            bpy.ops.object.mode_set(mode="POSE")
            pb = arm.pose.bones.get(target.name)
            if pb:
                pb.rotation_mode = "XYZ"
                pb.rotation_euler.x = angle
                bpy.context.view_layer.update()
                moved = sum(1 for b in arm.data.bones if finite(sum(abs(b.matrix_local.translation[i] - base[b.name][i]) for i in range(3))) > 0.35)
                if moved > 2:
                    deform_fail.append(label)
                pb.rotation_euler.x = 0
                bpy.context.view_layer.update()
            bpy.ops.object.mode_set(mode="OBJECT")
    check(not deform_fail, "deform-extreme", "warn", "极端姿势形变风险", "高风险姿势：{}".format(", ".join(deform_fail) or "无"), "重点修复肩 / 胯 / 肘 / 膝权重后重测。", issues)
    result["checks"]["deform"] = {"status": "warn" if deform_fail else "pass", "summary": "{} 个高风险姿势".format(len(deform_fail)), "issueCount": len(deform_fail)}


def main():
    start = os.times().elapsed
    cfg = load_config()
    source = cfg.get("source", "")
    result = result_template(cfg, source)
    try:
        static_check(cfg, result)
        blender_check(cfg, result)
        result["passed"] = not any(i.get("severity") == "error" for i in result["issues"])
        result["meta"].update({
            "vertices": result.get("checks", {}).get("topology", {}).get("summary", ""),
            "mode": cfg.get("mode", "check"),
        })
        report_path = cfg.get("reportPath", "")
        if report_path:
            html_report(result, report_path)
            result["reportPath"] = report_path
    except Exception as exc:
        result["error"] = str(exc)
        result["issues"].append({
            "code": "qa-exception", "severity": "error", "title": "质量检查异常",
            "detail": str(exc), "fix": "检查输入文件与 Blender 环境后重试。",
        })
        result["passed"] = False
    result["elapsedMs"] = int((os.times().elapsed - start) * 1000)
    write_result(result)
    log("done passed={} issues={}".format(result["passed"], len(result["issues"])))


if __name__ == "__main__":
    main()
