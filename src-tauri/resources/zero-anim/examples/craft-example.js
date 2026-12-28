// 示例：手作定格《黏土企鹅的煎蛋早晨》（ForgeCraft）
// 规格：1280×720 / 24fps / 8s；新建后请按作品实际规格（width / height / fps / duration）修改。
ForgeCraft.define({
  title: "黏土企鹅的煎蛋早晨",
  width: 1280,
  height: 720,
  fps: 24,
  duration: 8,
  material: "clay",
  palette: "warm",
  backdrop: "kitchen",
  seed: 20261228,
  actors: [
    { kind: "penguin", x: 0.44, y: 0.82, size: 1.02 },
    { kind: "chick", x: 0.8, y: 0.83, size: 0.66 },
  ],
  props: [
    { kind: "pan", x: 0.2, y: 0.84, size: 0.9 },
    { kind: "sun", x: 0.42, y: 0.16, size: 0.55 },
    { kind: "heart", x: 0.64, y: 0.42, size: 0.46 },
    { kind: "sparkle", x: 0.28, y: 0.3, size: 0.5 },
    { kind: "sparkle", x: 0.9, y: 0.46, size: 0.42 },
  ],
  events: [
    { t: 0, actor: 0, action: "popIn", duration: 0.45 },
    { t: 0.6, actor: 0, action: "wave", duration: 1.1 },
    { t: 1.9, actor: 0, action: "nod", duration: 0.8 },
    { t: 2.8, actor: 0, action: "jump", duration: 0.7 },
    { t: 3.6, actor: 0, action: "wobble", duration: 0.9 },
    { t: 4.6, actor: 0, action: "walkTo", duration: 1.2, toX: 0.58 },
    { t: 5.8, actor: 0, action: "happy", duration: 1.1 },
    { t: 0.5, actor: 1, action: "popIn", duration: 0.4 },
    { t: 1.4, actor: 1, action: "hop", duration: 1.0 },
    { t: 2.9, actor: 1, action: "hop", duration: 1.0 },
    { t: 5.6, actor: 1, action: "happy", duration: 1.2 },
  ],
  captions: [
    { t: 0.5, until: 2.7, text: "黏土小企鹅准备煎一个太阳蛋" },
    { t: 4.9, until: 7.2, text: "翻面成功！香味把小伙伴都引来了" },
  ],
});
