import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  // 线上发布构建（GitHub Actions release.yml 设置 FORGE_PUBLIC_BUILD=1）隐藏「任务中心」（作者本机自升级工具）；
  // 本机 local_update.sh / 开发 / 冒烟构建不带该变量，仍保留任务中心。
  define: {
    __FORGE_PUBLIC_BUILD__: JSON.stringify(process.env.FORGE_PUBLIC_BUILD === "1"),
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: { target: "es2021" },
});
