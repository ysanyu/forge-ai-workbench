// 工具库 · 抖音造世界（造世界编辑器 / douyin-world CLI）纯逻辑模块（无顶层 import，供 main.js / 单测共用）。
// 字段口径与 src-tauri/src/world_creator.rs 保持一致。

export const WORLD_INSTALL_GUIDE_URL =
  "https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.md";
export const WORLD_SKILL_NAME = "douyin-game-creator";
export const WORLD_GUIDE_TOPICS = [
  "workflow", "visual", "asset", "generation", "map", "prefab", "platform", "design",
  "recipes", "cover", "debug", "coverage", "quality", "building", "skill", "reference", "adapter",
];

const str = (v) => String(v ?? "").trim();

export function normalizeDoctorCheck(raw) {
  const state = ["ok", "warn", "fail"].includes(raw?.state)
    ? raw.state
    : raw?.ok === true
      ? "ok"
      : raw?.ok === "warn"
        ? "warn"
        : "fail";
  return {
    label: str(raw?.label) || str(raw?.id) || "检查项",
    ok: state === "ok",
    state,
    detail: str(raw?.detail),
    code: str(raw?.code),
  };
}

export function normalizeDoctor(raw) {
  const checks = Array.isArray(raw?.checks) ? raw.checks.map(normalizeDoctorCheck) : [];
  return { ok: !!raw?.ok, checks, error: str(raw?.error) };
}

/** 环境检查汇总：通过 / 警告 / 未通过 三态计数（`doctor` 里 ok 可能是 true / false / "warn"）。 */
export function summarizeDoctor(doctor) {
  const checks = Array.isArray(doctor?.checks) ? doctor.checks.map(normalizeDoctorCheck) : [];
  const ok = checks.filter((c) => c.state === "ok").length;
  const warn = checks.filter((c) => c.state === "warn").length;
  const fail = checks.filter((c) => c.state === "fail").length;
  return { total: checks.length, ok, warn, fail, ready: !!doctor?.ok && fail === 0, checks };
}

export function normalizeSkill(raw) {
  return {
    state: str(raw?.state) || "missing",
    path: str(raw?.path),
    version: str(raw?.version),
    current: !!raw?.current,
    connected: !!raw?.connected,
    detected: !!raw?.detected,
  };
}

/** Claude Skill 是否已接入（linked / installed 且不是过期版本）。 */
export function skillReady(skill) {
  const s = normalizeSkill(skill);
  return (s.state === "linked" || s.state === "installed") && (s.current !== false);
}

export function skillStateLabel(skill) {
  const s = normalizeSkill(skill);
  if (s.state === "linked" || s.state === "installed") return s.current === false ? "已安装（版本旧）" : "已接入";
  if (s.state === "unknown") return "未检查";
  return "未安装";
}

export function normalizeWorldProject(raw) {
  const dir = str(raw?.projectPath) || str(raw?.projectRoot) || str(raw?.dir) || str(raw?.path);
  const name = str(raw?.name) || str(raw?.projectName) || dir.split(/[\\/]/).filter(Boolean).pop() || "未命名项目";
  return { name, dir, id: str(raw?.id), cover: str(raw?.cover), raw: raw && typeof raw === "object" ? raw : {} };
}

export function normalizeWorldProjects(list) {
  if (!Array.isArray(list)) return [];
  return list
    .filter((x) => x && typeof x === "object")
    .map(normalizeWorldProject)
    .filter((p) => p.name || p.dir);
}

/** 页面状态归一（`world_creator_state` 返回）。 */
export function normalizeWorldState(raw) {
  const doc = normalizeDoctor(raw?.doctor);
  const projects = normalizeWorldProjects(raw?.projects);
  const instances = Array.isArray(raw?.instances) ? raw.instances : [];
  return {
    installed: !!raw?.installed,
    cliPath: str(raw?.cliPath),
    version: str(raw?.version),
    appPath: str(raw?.appPath),
    appExists: !!raw?.appExists,
    doctor: doc,
    skill: normalizeSkill(raw?.skill),
    instances,
    projects,
    guideUrl: str(raw?.guideUrl) || WORLD_INSTALL_GUIDE_URL,
    workDir: str(raw?.workDir),
    skillName: str(raw?.skillName) || WORLD_SKILL_NAME,
  };
}

/** `world_creator_guide` 返回归一。 */
export function normalizeGuideResult(raw) {
  return {
    topic: str(raw?.topic) || "workflow",
    text: String(raw?.text ?? ""),
  };
}
