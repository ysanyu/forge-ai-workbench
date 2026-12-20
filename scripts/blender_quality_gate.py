#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Forge · Blender 动捕动画质量闸门（随应用打包，纯本地运行）。

由 Forge Rust 外壳以 Blender 后台 --python 方式调用：检查一个 BVH 动作文件的
帧范围、足部滑移、关节角度、曲线噪声与骨骼命名规范，并产出结构化的 JSON 结果。
检查通过后外壳可再调用 export 阶段，把 BVH 导入 Blender、重定向到自带人形骨架、
烘焙动作并导出 FBX/BVH；本脚本本身不联网、不执行外部命令、不安装依赖。

环境变量（由外壳注入）：
  FORGE_GATE_STAGE   check | export
  FORGE_GATE_CONFIG  包含全部参数的 JSON 文件（见 Rust 端 quality_gate_config）
  FORGE_GATE_RESULT  结果 JSON 写出路径
"""

import json
import math
import os
import sys
import traceback
from html import escape

# 不依赖第三方库。Blender 里 bpy 可用时才导入。
try:
    import bpy
except ImportError:  # 允许本机 python3 直接做纯 BVH 静态检查（单测/回归用）
    bpy = None

CHECK_KEYS = ("frameRange", "footSlip", "jointAngle", "curveNoise", "boneNaming", "rootDrift", "boneMapping")
CHECK_LABELS = {
    "frameRange": "帧范围与时长",
    "footSlip": "足部滑移",
    "jointAngle": "关节角度",
    "curveNoise": "曲线噪声",
    "boneNaming": "骨骼命名规范",
    "rootDrift": "根位移漂移",
    "boneMapping": "骨骼映射完整性",
}
SEVERITY_ORDER = {"error": 0, "warn": 1, "info": 2}
# 重定向目标骨架用的标准人形骨骼（与 export_animation.build_rig 一致）。
# 检测源文件是否覆盖这些语义骨骼；缺失项会直接定位到骨骼名。
STANDARD_BONES = (
    "Hips", "Spine", "Chest", "Neck", "Head",
    "LeftArm", "LeftForeArm", "LeftHand", "RightArm", "RightForeArm", "RightHand",
    "LeftUpLeg", "LeftLeg", "LeftFoot", "RightUpLeg", "RightLeg", "RightFoot",
)
# 常见别名：Mixamo / BVH / Blender .L .R / 中文命名都归一到标准骨骼。
BONE_ALIASES = {
    "hips": "Hips", "hip": "Hips", "pelvis": "Hips", "root": "Hips", "盆骨": "Hips", "髋": "Hips",
    "spine": "Spine", "spine1": "Spine", "spine0": "Spine", "脊柱": "Spine",
    "chest": "Chest", "spine2": "Chest", "upperchest": "Chest", "胸腔": "Chest",
    "neck": "Neck", "脖子": "Neck",
    "head": "Head", "头": "Head",
    "leftarm": "LeftArm", "larm": "LeftArm", "upperarml": "LeftArm", "左臂": "LeftArm",
    "leftforearm": "LeftForeArm", "leftlowerarm": "LeftForeArm", "lowerarml": "LeftForeArm", "左前臂": "LeftForeArm",
    "lefthand": "LeftHand", "handl": "LeftHand", "左手": "LeftHand",
    "rightarm": "RightArm", "rarm": "RightArm", "upperarmr": "RightArm", "右臂": "RightArm",
    "rightforearm": "RightForeArm", "rightlowerarm": "RightForeArm", "lowerarmr": "RightForeArm", "右前臂": "RightForeArm",
    "righthand": "RightHand", "handr": "RightHand", "右手": "RightHand",
    "leftupleg": "LeftUpLeg", "leftthigh": "LeftUpLeg", "thighl": "LeftUpLeg", "左大腿": "LeftUpLeg",
    "leftleg": "LeftLeg", "leftlowerleg": "LeftLeg", "leftcalf": "LeftLeg", "lowerrleg": "LeftLeg", "左小腿": "LeftLeg",
    "leftfoot": "LeftFoot", "footl": "LeftFoot", "左脚": "LeftFoot",
    "rightupleg": "RightUpLeg", "rightthigh": "RightUpLeg", "thighr": "RightUpLeg", "右大腿": "RightUpLeg",
    "rightleg": "RightLeg", "rightlowerleg": "RightLeg", "rightcalf": "RightLeg", "lowerlegr": "RightLeg", "右小腿": "RightLeg",
    "rightfoot": "RightFoot", "footr": "RightFoot", "右脚": "RightFoot",
}


def normalize_bone_name(name):
    """把骨骼名归一成匹配 Key：去空格 / 下划线 / 点 / 连字符，小写。"""
    return "".join(ch for ch in str(name).lower() if ch.isalnum())


def canonical_bone(name):
    """返回该骨骼对应的标准骨骼名，无法映射时返回空串。"""
    key = normalize_bone_name(name)
    if not key:
        return ""
    if key in BONE_ALIASES:
        return BONE_ALIASES[key]
    # 处理 foot.l / LeftFoot.001 / mixamorig:LeftFoot 之类的前缀与大小写
    for sep in (":", "|", "/"):
        if sep in key:
            tail = canonical_bone(key.split(sep)[-1])
            if tail:
                return tail
    base = key.rstrip("0123456789")
    if base and base in BONE_ALIASES:
        return BONE_ALIASES[base]
    return ""


def log(msg):
    print("FORGE_GATE " + str(msg), flush=True)


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def finite(v, default=0.0):
    try:
        f = float(v)
        return f if math.isfinite(f) else default
    except (TypeError, ValueError):
        return default


def vec3_sub(a, b):
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]


def vec3_len(a):
    return math.sqrt(sum(v * v for v in a))


def dist3(a, b):
    return vec3_len(vec3_sub(a, b))


# ---------------------------------------------------------------------------
# BVH 解析（只读取用户选定的本地文件，不修改原文件）
# ---------------------------------------------------------------------------

class Bone:
    __slots__ = ("name", "parent", "offset", "channels", "frames", "children", "_slice")

    def __init__(self, name, parent=None):
        self.name = name
        self.parent = parent
        self.offset = [0.0, 0.0, 0.0]
        self.channels = []
        self.frames = []
        self.children = []
        self._slice = None


def parse_bvh(path):
    """返回 (bones, ordered, frame_time, frame_count)。容忍注释和 CRLF。"""
    with open(path, "r", encoding="utf-8", errors="replace") as fp:
        raw = fp.read()
    lines = []
    for line in raw.splitlines():
        s = line.strip()
        if s and not s.startswith("#"):
            lines.append(s)
    if not lines or lines[0].upper() != "HIERARCHY":
        raise ValueError("不是有效的 BVH 文件（缺少 HIERARCHY 头）")
    i = 1
    bones = []
    ordered = []

    def parse_bone(indent, parent):
        nonlocal i
        if i >= len(lines) or not lines[i].upper().startswith(("JOINT ", "ROOT ", "END SITE")):
            raise ValueError("BVH 骨架定义不完整（第 %d 行）" % (i + 1))
        head = lines[i]
        i += 1
        upper = head.upper()
        if upper.startswith("END SITE"):
            name = head[9:].strip() or "EndSite"
        else:
            name = head.split(None, 1)[1].strip() if len(head.split(None, 1)) > 1 else "Bone"
        bone = Bone(name, parent)
        bones.append(bone)
        ordered.append(bone)
        if i >= len(lines) or lines[i] != "{":
            raise ValueError("BVH 节点 %s 缺少 {" % name)
        i += 1
        while i < len(lines) and lines[i] != "}":
            parts = lines[i].split()
            key = parts[0].upper()
            if key == "OFFSET" and len(parts) >= 4:
                bone.offset = [finite(x) for x in parts[1:4]]
            elif key == "CHANNELS" and len(parts) >= 2:
                bone.channels = [c.upper() for c in parts[2:]]
            elif key == "END" and len(parts) >= 2 and parts[1].upper() == "SITE":
                child = parse_bone(indent + 1, bone)
                bone.children.append(child)
                continue
            elif key.upper() in ("JOINT", "ROOT"):
                child = parse_bone(indent + 1, bone)
                bone.children.append(child)
                continue
            i += 1
        if i >= len(lines):
            raise ValueError("BVH 节点 %s 缺少 }" % name)
        i += 1
        return bone

    root = parse_bone(0, None)
    while i < len(lines) and lines[i].upper() != "MOTION":
        i += 1
    if i >= len(lines):
        raise ValueError("BVH 缺少 MOTION 段")
    i += 1  # 跳过 MOTION
    frames = 0
    frame_time = 1.0 / 30.0
    while i < len(lines):
        key = lines[i].upper().split(":")[0].strip()
        if key.startswith("FRAMES") and ":" in lines[i]:
            frames = int(finite(lines[i].split(":", 1)[1], 0))
        elif key.startswith("FRAME TIME") and ":" in lines[i]:
            frame_time = finite(lines[i].split(":", 1)[1], 1.0 / 30.0)
        elif key.startswith("FRAME"):
            # 已经是数据行（有些文件不写 Frames:，直接用数字）
            break
        else:
            break
        i += 1
    if frames <= 0:
        raise ValueError("BVH 的帧数为 0")
    if frame_time <= 0:
        frame_time = 1.0 / 30.0
    channel_names = []
    channel_index = {}
    for b in ordered:
        start = len(channel_names)
        if b.channels:  # End Site 没有通道，不能计入每帧数据
            for c in b.channels:
                channel_names.append((b, c))
        channel_index[id(b)] = (start, start + len(b.channels))
    expected = len(channel_names)
    data = []
    while i < len(lines):
        vals = [finite(x) for x in lines[i].replace("\t", " ").split()]
        if len(vals) == expected:
            data.append(vals)
        elif len(vals) > expected:
            # 前面多出一列（罕见）：只取尾部精确数量，避免整帧错位
            data.append(vals[-expected:])
        i += 1
    if not data:
        raise ValueError("BVH 的 MOTION 段没有可用帧数据")
    # 前两帧常是参考姿势/初始化帧（如 Mixamo 的 T-pose 与第 1 帧重复），检查时跳过
    for b in ordered:
        start = channel_index.get(id(b), (0, 0))[0]
        b.frames = [row[start:start + len(b.channels)] for row in data]
    return root, ordered, frame_time, len(data), channel_names


def fi_len(bone, ordered, channel_names):
    """返回该骨骼每帧的通道起点（遍历通道映射，不依赖缓存）。"""
    idx = 0
    for b, _ in channel_names:
        if b is bone:
            return idx
        idx += 1
    return 0


def world_position(bone, frame, channel_names):
    """用 BVH 的 OFFSET + 平移通道累加出关节的世界坐标（不处理旋转的复杂链，够做滑移检测）。"""
    pos = [0.0, 0.0, 0.0]
    chain = []
    cur = bone
    while cur is not None:
        chain.append(cur)
        cur = cur.parent
    chain.reverse()
    for b in chain:
        pos[0] += b.offset[0]
        pos[1] += b.offset[1]
        pos[2] += b.offset[2]
        start = fi_len(b, ordered_ref[0], channel_names)
        for j, ch in enumerate(b.channels):
            if ch.startswith("XPOSITION"):
                pos[0] += b.frames[frame][j]
            elif ch.startswith("YPOSITION"):
                pos[1] += b.frames[frame][j]
            elif ch.startswith("ZPOSITION"):
                pos[2] += b.frames[frame][j]
    return pos


# 由 check_bvh 设置的模块级引用（world_position 内部使用，避免到处传参）
ordered_ref = [[]]


def find_bones(ordered, keywords):
    out = []
    for b in ordered:
        low = b.name.lower().strip()
        if any(k in low for k in keywords):
            out.append(b)
    return out


def make_issue(code, severity, title, detail, fix, key, count=1):
    return {
        "code": code,
        "severity": severity,
        "title": title,
        "detail": detail,
        "fix": fix,
        "key": key,
        "count": count,
    }


def check_bvh(cfg, result):
    path = cfg["bvh"]
    file_name = os.path.basename(path)
    try:
        root, ordered, frame_time, frame_count, channel_names = parse_bvh(path)
    except Exception as exc:
        result["checks"]["frameRange"] = {
            "status": "error",
            "label": "帧范围与文件结构",
            "summary": "BVH 文件无法解析",
        }
        result["issues"].append(make_issue(
            "PARSE_FAIL", "error", "BVH 文件无法解析",
            "%s：%s" % (file_name, exc),
            "确认文件是标准 BVH（含 HIERARCHY 与 MOTION 段），重新导出或换一个文件。",
            "parse:" + file_name,
        ))
        return
    ordered_ref[0] = ordered
    fps = 1.0 / frame_time
    duration = frame_count * frame_time
    result["meta"].update({
        "fileName": file_name,
        "frames": frame_count,
        "fps": round(fps, 3),
        "durationSec": round(duration, 3),
        "bones": len(ordered),
        "root": root.name,
        "channels": sum(len(b.channels) for b in ordered),
    })

    # 1. 帧范围：帧数、帧率、时长、每帧通道数一致性
    fr_issues = []
    min_frames = int(cfg.get("minFrames", 2))
    max_frames = int(cfg.get("maxFrames", 20000))
    if frame_count < min_frames:
        fr_issues.append(make_issue(
            "FRAMES_TOO_FEW", "error", "动作帧数太少",
            "只有 %d 帧（要求至少 %d 帧）" % (frame_count, min_frames),
            "重新导出更长的动作，或确认没有把只有一帧的参考姿势当成正式动作。",
            "frames:few",
        ))
    if frame_count > max_frames:
        fr_issues.append(make_issue(
            "FRAMES_TOO_MANY", "warn", "动作帧数超出建议范围",
            "有 %d 帧（建议不超过 %d 帧），烘焙时间会明显变长" % (frame_count, max_frames),
            "在导出端先截取有效区间，或调高「最大帧数」门槛（若确实需要长动作）。",
            "frames:many",
        ))
    if fps < 12 or fps > 144:
        fr_issues.append(make_issue(
            "FPS_ABNORMAL", "warn", "帧率不在常见范围",
            "Frame Time=%.5f 对应约 %.1f fps（建议 12~144）" % (frame_time, fps),
            "确认导出时的采样率设置；动捕常见 30/60 fps，Blender 时间轴需保持一致。",
            "frames:fps",
        ))
    if duration < 0.2:
        fr_issues.append(make_issue(
            "DURATION_TOO_SHORT", "error", "动作时长过短",
            "整段动作只有 %.2f 秒，无法形成有效动画" % duration,
            "检查导出是否只截取了一小段，或是否有大量重复帧。",
            "frames:duration",
        ))
    set_check(result, "frameRange", fr_issues,
              "共 %d 帧 · %.1f fps · %.2f 秒" % (frame_count, fps, duration))

    # 2. 足部滑移：接触地面时水平位移是否过大
    foot_bones = find_bones(ordered, ("foot", "ankle", "toe", "脚", "踝"))
    slip_limit = float(cfg.get("footSlipThreshold", 0.035))
    slip_issues = []
    slip_samples = []
    if not foot_bones:
        slip_issues.append(make_issue(
            "NO_FOOT_BONES", "error", "找不到足部骨骼",
            "骨骼名里没有 foot / ankle / toe 或「脚 / 踝」，无法检测足部滑移",
            "在 BVH 里使用 Mixamo 风格命名（LeftFoot / RightFoot），或关闭足部滑移检查。",
            "foot:missing",
        ))
    else:
        # 先估计地面高度：所有足部骨骼 Z 的低分位（避免被腾空帧拉高）
        zs = [world_position(b, f, channel_names)[2] for b in foot_bones for f in range(frame_count)]
        if zs:
            sorted_z = sorted(zs)
            ground_z = sorted_z[int(len(sorted_z) * 0.05)]
            for b in foot_bones[:4]:
                prev = None
                for f in range(frame_count):
                    p = world_position(b, f, channel_names)
                    if prev is not None and p[2] <= ground_z + 0.06:
                        d = math.hypot(p[0] - prev[0], p[1] - prev[1])
                        if d > slip_limit:
                            slip_samples.append({
                                "bone": b.name,
                                "frame": f + 1,
                                "distance": round(d, 4),
                                "threshold": slip_limit,
                            })
                    prev = p
            if slip_samples:
                worst = max(slip_samples, key=lambda s: s["distance"])
                slip_issues.append(make_issue(
                    "FOOT_SLIP", "warn", "检测到足部滑移",
                    "%d 帧的足部在贴近地面时水平移动超过 %.3f m，最大 %.3f m（%s 第 %d 帧）" % (
                        len(slip_samples), slip_limit, worst["distance"], worst["bone"], worst["frame"]),
                    "在 Blender 的 NLA/Graph Editor 里对足部加 IK 约束或锁定接触帧的水平位移；"
                    "也可用 Forge 的本地配方脚本做足部锁定烘焙。",
                    "foot:slip", len(slip_samples),
                ))
    set_check(result, "footSlip", slip_issues,
              "检查 %d 根足部骨骼 · 阈值 %.3f m%s" % (
                  len(foot_bones), slip_limit, " · %d 处异常" % len(slip_samples) if slip_samples else ""))
    result["samples"]["footSlip"] = slip_samples[:12]

    # 3. 关节角度：常见关节在相邻帧间的突变
    joint_bones = find_bones(ordered, ("knee", "elbow", "hip", "shoulder", "膝", "肘", "髋", "肩"))
    angle_limit = float(cfg.get("jointAngleThreshold", 65.0))
    angle_issues = []
    angle_samples = []
    if not joint_bones:
        angle_issues.append(make_issue(
            "NO_JOINT_BONES", "warn", "找不到主要关节骨骼",
            "没有 knee / elbow / hip / shoulder 或「膝 / 肘 / 髋 / 肩」，只做了粗略角度检查",
            "使用标准人体骨骼命名后再检查，可获得更准确的关节角度报告。",
            "joint:missing",
        ))
    else:
        for b in joint_bones[:12]:
            rot = []
            for ch in b.channels:
                if "ROTATION" in ch:
                    rot.append([finite(b.frames[f][b.channels.index(ch)]) for f in range(frame_count)])
            if not rot:
                continue
            for f in range(1, frame_count):
                jump = max(abs(r[f] - r[f - 1]) for r in rot)
                if jump > angle_limit:
                    angle_samples.append({
                        "bone": b.name,
                        "frame": f + 1,
                        "deltaDeg": round(jump, 2),
                        "threshold": angle_limit,
                    })
        if angle_samples:
            worst = max(angle_samples, key=lambda s: s["deltaDeg"])
            angle_issues.append(make_issue(
                "JOINT_JUMP", "error", "关节角度出现突变",
                "%d 处相邻帧角度变化超过 %.0f°，最大 %.0f°（%s 第 %d 帧）" % (
                    len(angle_samples), angle_limit, worst["deltaDeg"], worst["bone"], worst["frame"]),
                "这是典型的坏帧/骨骼映射错位。先在 Blender Dope Sheet 删除对应帧，"
                "确认重定向时源骨架与目标骨架的轴向一致，再重新烘焙。",
                "joint:jump", len(angle_samples),
            ))
    set_check(result, "jointAngle", angle_issues,
              "检查 %d 根关节骨骼 · 阈值 %.0f°/帧%s" % (
                  len(joint_bones), angle_limit, " · %d 处突变" % len(angle_samples) if angle_samples else ""))
    result["samples"]["jointAngle"] = angle_samples[:12]

    # 4. 曲线噪声：二阶差分持续过大（画面抖动）
    noise_limit = float(cfg.get("noiseThreshold", 12.0))
    noise_issues = []
    noise_samples = []
    sample_count = 0
    for b in ordered:
        if not b.channels or frame_count < 3:
            continue
        for ci, ch in enumerate(b.channels):
            if "ROTATION" not in ch and "POSITION" not in ch:
                continue
            vals = [finite(b.frames[f][ci]) for f in range(frame_count)]
            second = [abs(vals[f + 1] - 2 * vals[f] + vals[f - 1]) for f in range(1, frame_count - 1)]
            sample_count += 1
            over = [(f + 2, s) for f, s in enumerate(second) if s > noise_limit]
            if over:
                f, s = max(over, key=lambda x: x[1])
                noise_samples.append({
                    "bone": b.name, "channel": ch, "frame": f,
                    "jitter": round(s, 3), "threshold": noise_limit,
                })
    if noise_samples:
        worst = max(noise_samples, key=lambda s: s["jitter"])
        noise_issues.append(make_issue(
            "CURVE_NOISE", "warn", "曲线存在高频抖动",
            "%d 条曲线二阶差分超过 %.1f，最大 %.1f（%s.%s 第 %d 帧）" % (
                len(noise_samples), noise_limit, worst["jitter"], worst["bone"], worst["channel"], worst["frame"]),
            "烘焙前在 Graph Editor 里对噪声曲线做 Smooth / 降采样；"
            "若是动捕原始抖动，先做低通滤波再导入 Blender。",
            "curve:noise", len(noise_samples),
        ))
    set_check(result, "curveNoise", noise_issues,
              "扫描 %d 条曲线 · 阈值 %.1f%s" % (
                  sample_count, noise_limit, " · %d 条异常" % len(noise_samples) if noise_samples else ""))
    result["samples"]["curveNoise"] = noise_samples[:12]

    # 5. 骨骼命名规范：建议 Mixamo / Unity 风格，检查左右对称与非法字符
    naming_issues = []
    allowed = []
    bad_names = []
    for b in ordered:
        n = b.name.strip()
        if not n or any(ord(c) < 32 for c in n) or "," in n or ";" in n:
            bad_names.append(n or "(空)")
        else:
            allowed.append(n)
    if bad_names:
        naming_issues.append(make_issue(
            "BONE_NAME_INVALID", "error", "骨骼名包含非法字符",
            "发现 %d 个异常骨骼名：%s" % (len(bad_names), "、".join(bad_names[:5])),
            "在源软件里重命名骨骼（只保留字母、数字、下划线与点号），再重新导出 BVH。",
            "name:invalid", len(bad_names),
        ))
    left = [n for n in allowed if n.lower().startswith(("left", "l_")) or ".l" in n.lower()]
    right = [n for n in allowed if n.lower().startswith(("right", "r_")) or ".r" in n.lower()]
    if not left and not right:
        naming_issues.append(make_issue(
            "BONE_NAME_NO_SIDE", "warn", "骨骼缺少左右标识",
            "没有发现 Left/Right、L_/R_ 或 .L/.R 命名，重定向时容易左右颠倒",
            "改成 Mixamo 风格（LeftFoot / RightFoot）或 Blender 风格（foot.L / foot.R）。",
            "name:side",
        ))
    elif abs(len(left) - len(right)) > 2:
        naming_issues.append(make_issue(
            "BONE_NAME_ASYMMETRIC", "warn", "左右骨骼数量不对称",
            "左侧 %d 根 / 右侧 %d 根，重定向可能丢失一侧动作" % (len(left), len(right)),
            "核对源骨架是否完整；非对称角色（如断臂）可忽略此提示。",
            "name:asym",
        ))
    expected = cfg.get("expectedBones") or []
    if expected:
        present = set(n.lower() for n in allowed)
        missing = [n for n in expected if str(n).lower() not in present]
        if missing:
            naming_issues.append(make_issue(
                "BONE_NAME_MISSING", "warn", "缺少约定的骨骼",
                "缺少：%s" % "、".join(missing[:8]),
                "按目标骨架补齐骨骼，或在配置里更新「期望骨骼」列表。",
                "name:missing", len(missing),
            ))
    set_check(result, "boneNaming", naming_issues,
              "共 %d 根骨骼 · 左 %d / 右 %d%s" % (
                  len(ordered), len(left), len(right), " · %d 处异常" % len(naming_issues) if naming_issues else ""))

    # 6. 根位移漂移：根骨骼水平位移突变（滑步 / 坐标跳变）
    check_root_drift(cfg, result, root, channel_names, frame_count)
    # 7. 骨骼映射完整性：源骨骼能否映射到重定向目标骨架
    check_bone_mapping(cfg, result, ordered)


def set_check(result, key, issues, summary):
    sev = "pass"
    for it in issues:
        if it["severity"] == "error":
            sev = "error"
            break
        if it["severity"] == "warn" and sev != "error":
            sev = "warn"
    result["checks"][key] = {
        "status": sev,
        "label": CHECK_LABELS[key],
        "summary": summary,
        "issueCount": len(issues),
    }
    result["issues"].extend(issues)


def check_root_drift(cfg, result, root, channel_names, frame_count):
    """根位移漂移：根骨骼 X/Z 平移在相邻帧间突变（滑步 / 坐标跳变）。"""
    drift_limit = float(cfg.get("rootDriftThreshold", 0.12))
    drift_issues = []
    drift_samples = []
    if root is None:
        set_check(result, "rootDrift", [], "没有根骨骼，跳过漂移检查")
        return
    root_channels = [(ci, ch) for ci, (b, ch) in enumerate(channel_names) if b is root]
    x_idx = next((ci for ci, ch in root_channels if ch.startswith("XPOSITION")), None)
    z_idx = next((ci for ci, ch in root_channels if ch.startswith("ZPOSITION")), None)
    if x_idx is None and z_idx is None:
        set_check(result, "rootDrift", [], "根骨骼没有位移通道（纯旋转根），跳过漂移检查")
        return
    frames = root.frames
    if len(frames) < 2:
        set_check(result, "rootDrift", [], "帧数不足，跳过漂移检查")
        return
    for f in range(1, min(frame_count, len(frames))):
        dx = finite(frames[f][x_idx] - frames[f - 1][x_idx]) if x_idx is not None else 0.0
        dz = finite(frames[f][z_idx] - frames[f - 1][z_idx]) if z_idx is not None else 0.0
        jump = math.hypot(dx, dz)
        if jump > drift_limit:
            drift_samples.append({
                "bone": root.name, "frame": f + 1, "distance": round(jump, 4),
                "threshold": drift_limit, "channel": "XZposition",
            })
    if drift_samples:
        worst = max(drift_samples, key=lambda s: s["distance"])
        drift_issues.append(make_issue(
            "ROOT_DRIFT", "error", "根位移出现跳变",
            "%d 帧根骨骼水平位移超过 %.3f m，最大 %.3f m（%s 第 %d 帧）" % (
                len(drift_samples), drift_limit, worst["distance"], worst["bone"], worst["frame"]),
            "检查动捕导出时的根节点坐标是否突变；在 Blender 里用 Graph Editor 平滑 Hips 的 X/Z 位移曲线，"
            "或启用根位移锁定后重新烘焙。",
            "root:drift", len(drift_samples),
        ))
    set_check(result, "rootDrift", drift_issues,
              "根骨骼 %s · 阈值 %.3f m/帧%s" % (
                  root.name, drift_limit, " · %d 处跳变" % len(drift_samples) if drift_samples else ""))
    result["samples"]["rootDrift"] = drift_samples[:12]


def check_bone_mapping(cfg, result, ordered):
    """骨骼映射完整性：源骨骼能否映射到重定向目标骨架的标准人形骨骼。"""
    mapping_issues = []
    mapping_samples = []
    mapped = {}
    for b in ordered:
        canon = canonical_bone(b.name)
        if canon and canon not in mapped:
            mapped[canon] = b.name
    missing = [b for b in STANDARD_BONES if b not in mapped]
    result["meta"]["mappedBones"] = len(mapped)
    result["meta"]["mappedNames"] = sorted(mapped.keys())
    if missing:
        for std in missing:
            mapping_samples.append({"bone": std, "channel": "", "frame": 0,
                                    "jitter": 0, "threshold": 0, "detail": "缺少映射"})
        # 完全无法映射（如只有自定义骨骼）算失败；部分缺失给警告，
        # 因为不少动捕只带上半身，仍能重定向已覆盖的骨骼。
        severity = "error" if not mapped else "warn"
        mapping_issues.append(make_issue(
            "BONE_MAPPING_MISSING", severity,
            "骨骼映射缺失，无法完整重定向" if severity == "error" else "部分骨骼未映射",
            "缺少 %d 根标准骨骼：%s" % (len(missing), "、".join(missing[:8])),
            "把源动作骨骼统一成 Mixamo 风格（Hips / LeftFoot / foot.L 均可识别），"
            "或补齐缺失骨骼后重新导出；Forge 导出时会按标准名映射到内置人形骨架。",
            "mapping:missing", len(missing),
        ))
    set_check(result, "boneMapping", mapping_issues,
              "已映射 %d / %d 根标准骨骼%s" % (
                  len(mapped), len(STANDARD_BONES), " · 缺 %d" % len(missing) if missing else ""))
    result["samples"]["boneMapping"] = mapping_samples[:12]


# ---------------------------------------------------------------------------
# 导出：导入 BVH → 重定向到内置人形骨架 → 烘焙 → 导出 FBX/BVH（仅 Blender 内可用）
# ---------------------------------------------------------------------------

def build_rig():
    """在空场景里建一套 15 骨人形骨架，返回 armature 对象。"""
    arm_data = bpy.data.armatures.new("ForgeGateRig")
    arm = bpy.data.objects.new("ForgeGateRig", arm_data)
    bpy.context.collection.objects.link(arm)
    bpy.context.view_layer.objects.active = arm
    arm.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    spec = [
        ("Hips", None, (0, 0, 1.0), (0, 0, 0.25)),
        ("Spine", "Hips", (0, 0, 1.25), (0, 0, 0.3)),
        ("Chest", "Spine", (0, 0, 1.55), (0, 0, 0.22)),
        ("Neck", "Chest", (0, 0, 1.77), (0, 0, 0.12)),
        ("Head", "Neck", (0, 0, 1.89), (0, 0, 0.22)),
        ("LeftArm", "Chest", (0.2, 0, 1.7), (0.22, 0, -0.05)),
        ("LeftForeArm", "LeftArm", (0.42, 0, 1.65), (0.22, 0, -0.04)),
        ("LeftHand", "LeftForeArm", (0.64, 0, 1.61), (0.1, 0, -0.02)),
        ("RightArm", "Chest", (-0.2, 0, 1.7), (-0.22, 0, -0.05)),
        ("RightForeArm", "RightArm", (-0.42, 0, 1.65), (-0.22, 0, -0.04)),
        ("RightHand", "RightForeArm", (-0.64, 0, 1.61), (-0.1, 0, -0.02)),
        ("LeftUpLeg", "Hips", (0.12, 0, 0.95), (0, 0, -0.45)),
        ("LeftLeg", "LeftUpLeg", (0.12, 0, 0.5), (0, 0, -0.43)),
        ("LeftFoot", "LeftLeg", (0.12, 0, 0.07), (0, 0.22, 0)),
        ("RightUpLeg", "Hips", (-0.12, 0, 0.95), (0, 0, -0.45)),
        ("RightLeg", "RightUpLeg", (-0.12, 0, 0.5), (0, 0, -0.43)),
        ("RightFoot", "RightLeg", (-0.12, 0, 0.07), (0, 0.22, 0)),
    ]
    for name, parent, head, tail in spec:
        b = arm_data.edit_bones.new(name)
        b.head = head
        b.tail = (head[0] + tail[0], head[1] + tail[1], head[2] + tail[2])
        if parent and parent in arm_data.edit_bones:
            b.parent = arm_data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    return arm


def export_animation(cfg, result):
    if bpy is None:
        raise RuntimeError("导出阶段必须在 Blender 里运行；静态检查可用 python3。")
    bvh = cfg["bvh"]
    out_dir = cfg["outDir"]
    formats = cfg.get("formats") or ["fbx"]
    os.makedirs(out_dir, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    # 导入动作源：BVH 用 import_anim.bvh，FBX 用 import_scene.fbx
    if os.path.splitext(bvh)[1].lower() == ".fbx":
        bpy.ops.import_scene.fbx(filepath=bvh)
    else:
        bpy.ops.import_anim.bvh(filepath=bvh, global_scale=1.0, frame_start=1, use_fps_scale=True,
                                update_scene_fps=True, update_scene_duration=True)
    source = None
    for obj in bpy.data.objects:
        if obj.type == "ARMATURE" and obj.animation_data and obj.animation_data.action:
            source = obj
            break
    if source is None:
        raise RuntimeError("BVH 导入后没有找到带动作的骨架，请确认文件里有 MOTION 数据。")
    action = source.animation_data.action
    frame_start = int(cfg.get("frameStart", 1))
    frame_end = int(cfg.get("frameEnd", 0)) or int(scene.frame_end)
    if frame_end <= frame_start:
        raise RuntimeError("导出帧范围无效：结束帧必须大于开始帧。")
    target = build_rig()
    # 重定向：按规范名映射源骨骼 → 目标骨骼；命名不规范时按名字精确匹配做兜底
    alias = {}
    for b in target.data.bones:
        alias[b.name.lower()] = b.name
        compact = b.name.lower().replace(" ", "").replace("_", "")
        alias[compact] = b.name
    mapped = 0
    for pb in source.pose.bones:
        key = pb.name.lower()
        dest = alias.get(key) or alias.get(key.replace(" ", "").replace("_", ""))
        if dest is None and key.endswith(".l"):
            dest = alias.get("left" + key[:-2].replace(" ", "").replace("_", ""))  # e.g. foot.l -> leftfoot
        if dest is None and key.endswith(".r"):
            dest = alias.get("right" + key[:-2].replace(" ", "").replace("_", ""))
        if dest is None:
            continue
        t = target.pose.bones.get(dest)
        if t is None:
            continue
        c = pb.constraints.new("COPY_ROTATION")
        c.target = source
        c.subtarget = pb.name
        c.target_space = "LOCAL"
        c.owner_space = "LOCAL"
        mapped += 1
    if mapped == 0:
        raise RuntimeError("源骨架与目标骨架没有可匹配的骨骼名，无法重定向。请统一成 Mixamo 风格命名。")
    # 烘焙：把约束结果写入目标骨架的关键帧，之后删除约束（可复用、可继续编辑）
    scene.frame_start = frame_start
    scene.frame_end = frame_end
    bpy.ops.object.select_all(action="DESELECT")
    target.select_set(True)
    bpy.context.view_layer.objects.active = target
    step = max(1, int(cfg.get("bakeStep", 1)))
    for frame in range(frame_start, frame_end + 1, step):
        scene.frame_set(frame)
        for pb in target.pose.bones:
            try:
                pb.keyframe_insert(data_path="rotation_quaternion", frame=frame,
                                   group="ForgeGate")
            except Exception:
                pass
        # 根骨骼位置也要烘焙，否则角色不会移动
        root = target.pose.bones.get("Hips")
        if root:
            try:
                root.keyframe_insert(data_path="location", frame=frame, group="ForgeGate")
            except Exception:
                pass
    for pb in target.pose.bones:
        for c in list(pb.constraints):
            if c.type == "COPY_ROTATION":
                pb.constraints.remove(c)
    bpy.ops.object.select_all(action="DESELECT")
    source.select_set(True)
    bpy.data.objects.remove(source, do_unlink=True)
    scene.frame_set(frame_start)
    exports = []
    base = cfg.get("name") or os.path.splitext(os.path.basename(bvh))[0]
    if "fbx" in formats:
        path = os.path.join(out_dir, base + ".fbx")
        bpy.ops.object.select_all(action="DESELECT")
        target.select_set(True)
        bpy.context.view_layer.objects.active = target
        bpy.ops.export_scene.fbx(filepath=path, use_selection=True, bake_anim=True,
                                 bake_anim_use_all_bones=True, bake_anim_step=1,
                                 object_types={"ARMATURE"}, add_leaf_bones=False)
        exports.append(path)
    if "bvh" in formats:
        path = os.path.join(out_dir, base + "-baked.bvh")
        bpy.ops.object.select_all(action="DESELECT")
        target.select_set(True)
        bpy.context.view_layer.objects.active = target
        bpy.ops.export_anim.bvh(filepath=path, frame_start=frame_start, frame_end=frame_end,
                                global_scale=1.0, target="ARMATURE")
        exports.append(path)
    blend = os.path.join(out_dir, base + ".blend")
    bpy.ops.wm.save_as_mainfile(filepath=blend)
    result["exports"] = exports
    result["blend"] = blend
    result["mappedBones"] = mapped
    log("EXPORTED %d files, mapped=%d" % (len(exports), mapped))


# ---------------------------------------------------------------------------
# 本地 HTML 报告（所有外部文本转义，无脚本、无网络请求）
# ---------------------------------------------------------------------------

def render_html(result, cfg):
    e = escape
    meta = result.get("meta", {})
    passed = result.get("passed")
    status = "通过" if passed else "未通过"
    cls = "ok" if passed else "bad"
    rows = []
    for key in CHECK_KEYS:
        c = result.get("checks", {}).get(key, {})
        st = c.get("status", "skip")
        label = c.get("label", key)
        rows.append(
            '<tr><td>%s</td><td><span class="pill %s">%s</span></td><td>%s</td></tr>'
            % (e(label), e(st), {"pass": "通过", "warn": "警告", "error": "失败", "skip": "跳过"}.get(st, st),
               e(c.get("summary", ""))))
    issues = result.get("issues", [])
    if issues:
        issue_html = "".join(
            '<li class="%s"><b>[%s] %s</b><div>%s</div><div class="fix">修复建议：%s</div></li>'
            % (e(i.get("severity", "")), e(i.get("code", "")), e(i.get("title", "")),
               e(i.get("detail", "")), e(i.get("fix", "")))
            for i in issues)
    else:
        issue_html = '<li class="pass">所有检查项均通过，没有需要修复的问题。</li>'
    samples = result.get("samples", {})
    sample_html = ""
    for group, items in samples.items():
        if not items:
            continue
        sample_html += '<h3>%s（前 %d 条）</h3><table><tr><th>骨骼</th><th>帧</th><th>数值</th><th>阈值</th><th>通道</th></tr>' % (
            e(group), len(items))
        for s in items:
            val = s.get("distance", s.get("deltaDeg", s.get("jitter", "")))
            sample_html += '<tr><td>%s</td><td>%s</td><td>%s</td><td>%s</td><td>%s</td></tr>' % (
                e(str(s.get("bone", ""))), e(str(s.get("frame", ""))), e(str(val)),
                e(str(s.get("threshold", ""))), e(str(s.get("channel", ""))))
        sample_html += "</table>"
    exports = result.get("exports") or []
    export_html = "".join('<li>%s</li>' % e(p) for p in exports) or "<li>未导出（检查未通过或未选择导出）</li>"
    return """<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<title>Forge · 动画质量闸门报告</title><style>
body{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;background:#0b0e14;color:#edf1f8;margin:0;padding:32px}}
h1{{font-size:24px;margin:0 0 8px}}h2{{font-size:17px;margin:28px 0 10px}}h3{{font-size:14px;color:#9db9ff;margin:18px 0 6px}}
.meta{{color:#909bb0;font-size:13px;margin-bottom:20px}}.pill{{display:inline-block;border-radius:12px;padding:2px 10px;font-size:12px}}
.pill.pass,.ok{{background:rgba(62,207,142,.16);color:#3ecf8e}}.pill.warn{{background:rgba(255,193,7,.16);color:#ffc107}}
.pill.error,.bad{{background:rgba(255,92,92,.16);color:#ff5c5c}}.pill.skip{{background:rgba(144,155,176,.16);color:#909bb0}}
table{{border-collapse:collapse;width:100%;font-size:13px}}th,td{{border:1px solid #283142;padding:8px 10px;text-align:left}}
th{{background:#161b24;color:#909bb0;font-weight:600}}ul{{padding-left:20px}}li{{margin:8px 0;line-height:1.6}}
li.warn{{border-left:3px solid #ffc107;padding-left:10px}}li.error{{border-left:3px solid #ff5c5c;padding-left:10px}}
li.pass{{border-left:3px solid #3ecf8e;padding-left:10px}}.fix{{color:#9db9ff;font-size:12px;margin-top:4px}}
code{{background:#161b24;padding:2px 6px;border-radius:4px}}
</style></head><body><h1>动画质量闸门报告 · <span class="{cls}">{status}</span></h1>
<div class="meta">源文件：<code>{file}</code> · 生成时间：{created} · 检查项：{nchecks} · 问题：{nissues}</div>
<h2>检查总览</h2><table><tr><th>检查项</th><th>状态</th><th>说明</th></tr>{rows}</table>
<h2>问题与修复建议</h2><ul>{issues}</ul>
<h2>异常样本</h2>{samples}
<h2>导出文件</h2><ul>{exports}</ul></body></html>""".format(
        cls=cls, status=e(status), file=e(meta.get("fileName", "")),
        created=e(result.get("createdAt", "")), nchecks=len(result.get("checks", {})),
        nissues=len(issues), rows="".join(rows), issues=issue_html,
        samples=sample_html, exports=export_html)


def check_fbx(cfg, result):
    """FBX 检查：仅在 Blender 后台可做。导入 FBX → 提取骨骼 / 帧 / 曲线 → 复用 BVH 检查逻辑。"""
    if bpy is None:
        raise RuntimeError("检查 FBX 需要在 Blender 后台运行（Forge 会自动调用本机 Blender）。")
    path = cfg["bvh"]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    try:
        bpy.ops.import_scene.fbx(filepath=path)
    except Exception as exc:
        raise RuntimeError("导入 FBX 失败：%s。请确认文件是标准 FBX 且未损坏。" % exc)
    armatures = [o for o in bpy.data.objects if o.type == "ARMATURE"]
    if not armatures:
        raise RuntimeError("FBX 里没有找到骨架（Armature），无法做动捕质量检查。")
    arm = armatures[0]
    scene = bpy.context.scene
    frame_start = int(scene.frame_start)
    frame_end = int(scene.frame_end)
    frame_count = max(1, frame_end - frame_start + 1)
    # 构建与 BVH 检查兼容的 Bone 对象（世界位置用静态 rest 位置近似）
    ordered = []
    for b in arm.data.bones:
        bone = Bone(b.name)
        bone.offset = [round(float(v), 5) for v in b.head_local]
        bone.channels = ["XPOSITION", "YPOSITION", "ZPOSITION", "XROTATION", "YROTATION", "ZROTATION"]
        ordered.append(bone)
    channel_names = []
    for b in ordered:
        for ch in b.channels:
            channel_names.append((b, ch))
    # 用 pose bone 的 location / rotation 在每帧采样（无 action 时保持 rest）
    for b in ordered:
        pb = arm.pose.bones.get(b.name)
        frames = []
        for f in range(frame_start, frame_end + 1):
            scene.frame_set(f)
            if pb is None:
                frames.append([0.0] * 6)
            else:
                loc = pb.matrix.translation if hasattr(pb.matrix, "translation") else pb.location
                frames.append([float(loc.x), float(loc.y), float(loc.z),
                               float(pb.rotation_euler.x), float(pb.rotation_euler.y), float(pb.rotation_euler.z)])
        b.frames = frames
    ordered_ref[0] = ordered
    root = ordered[0] if ordered else None
    result["meta"].update({
        "fileName": os.path.basename(path), "frames": frame_count,
        "fps": round(float(scene.render.fps), 3), "durationSec": round(frame_count / max(1, scene.render.fps), 3),
        "bones": len(ordered), "root": root.name if root else "", "channels": len(channel_names),
        "source": "fbx",
    })
    # 复用七项检查（frameRange 用已有元信息，其余走采样数据）
    fr_issues = []
    if frame_count < int(cfg.get("minFrames", 2)):
        fr_issues.append(make_issue("FRAMES_TOO_FEW", "error", "动作帧数太少",
                                    "只有 %d 帧" % frame_count, "重新导出更长的动作。", "frames:few"))
    set_check(result, "frameRange", fr_issues, "共 %d 帧 · %.1f fps" % (frame_count, float(scene.render.fps)))
    check_curve_samples(cfg, result, ordered, frame_count, channel_names)
    check_root_drift(cfg, result, root, channel_names, frame_count)
    check_bone_mapping(cfg, result, ordered)


def check_curve_samples(cfg, result, ordered, frame_count, channel_names):
    """从采样曲线检查抖动 / 关节突变（FBX 路径复用；BVH 路径已有专门实现）。"""
    noise_limit = float(cfg.get("noiseThreshold", 12.0))
    noise_samples = []
    angle_samples = []
    for b in ordered:
        for ci, ch in enumerate(b.channels):
            vals = [finite(b.frames[f][ci]) for f in range(min(frame_count, len(b.frames)))]
            if len(vals) < 3:
                continue
            second = [abs(vals[i + 1] - 2 * vals[i] + vals[i - 1]) for i in range(1, len(vals) - 1)]
            if second and max(second) > noise_limit:
                f = second.index(max(second)) + 2
                noise_samples.append({"bone": b.name, "channel": ch, "frame": f,
                                      "jitter": round(max(second), 3), "threshold": noise_limit})
    if noise_samples:
        worst = max(noise_samples, key=lambda s: s["jitter"])
        set_check(result, "curveNoise", [make_issue(
            "CURVE_NOISE", "warn", "曲线存在高频抖动",
            "%d 条曲线抖动超标，最大 %.1f（%s.%s 第 %d 帧）" % (
                len(noise_samples), worst["jitter"], worst["bone"], worst["channel"], worst["frame"]),
            "烘焙前在 Graph Editor 做 Smooth / 低通滤波，删除坏帧。", "curve:noise", len(noise_samples))],
            "扫描 %d 条曲线 · %d 条异常" % (len(channel_names), len(noise_samples)))
        result["samples"]["curveNoise"] = noise_samples[:12]
    else:
        set_check(result, "curveNoise", [], "扫描 %d 条曲线，未发现抖动" % len(channel_names))
    for key in ("footSlip", "jointAngle", "boneNaming"):
        if key not in result["checks"]:
            set_check(result, key, [], "FBX 静态采样暂不检查此项")


def run_blender_check(cfg, result):
    """在 Blender 内根据输入扩展名分派检查。"""
    ext = os.path.splitext(cfg["bvh"])[1].lower()
    if ext == ".fbx":
        check_fbx(cfg, result)
    else:
        check_bvh(cfg, result)


def main():
    cfg_path = os.environ.get("FORGE_GATE_CONFIG", "")
    result_path = os.environ.get("FORGE_GATE_RESULT", "")
    stage = os.environ.get("FORGE_GATE_STAGE", "check")
    if not cfg_path or not result_path:
        print("缺少 FORGE_GATE_CONFIG / FORGE_GATE_RESULT", file=sys.stderr)
        sys.exit(2)
    with open(cfg_path, "r", encoding="utf-8") as fp:
        cfg = json.load(fp)
    result = {
        "stage": stage,
        "createdAt": cfg.get("createdAt", ""),
        "checks": {},
        "issues": [],
        "samples": {},
        "exports": [],
        "passed": False,
        "error": "",
        "meta": {},
    }
    try:
        if stage == "export":
            check_bvh(cfg, result)
            # 导出前自动跑闸门：有 error 级问题直接拒绝（warn 仅提示）
            if result["issues"] and any(i["severity"] == "error" for i in result["issues"]):
                result["error"] = "质量检查存在失败项，已阻止导出。请先按报告里的修复建议处理。"
            else:
                export_animation(cfg, result)
                result["passed"] = True
        else:
            ext = os.path.splitext(cfg["bvh"])[1].lower()
            if ext == ".fbx":
                run_blender_check(cfg, result)
            else:
                check_bvh(cfg, result)
            result["passed"] = not any(i["severity"] == "error" for i in result["issues"])
            if cfg.get("reportPath"):
                os.makedirs(os.path.dirname(cfg["reportPath"]) or ".", exist_ok=True)
                with open(cfg["reportPath"], "w", encoding="utf-8") as fp:
                    fp.write(render_html(result, cfg))
                result["reportPath"] = cfg["reportPath"]
        log("RESULT passed=%s issues=%d" % (result["passed"], len(result["issues"])))
    except Exception as exc:
        traceback.print_exc()
        result["error"] = str(exc) or exc.__class__.__name__
        log("ERROR " + result["error"])
    with open(result_path, "w", encoding="utf-8") as fp:
        json.dump(result, fp, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
