import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Tauri 使用 file:// 协议，固定端口便于开发
  server: {
    port: 1420,
    strictPort: true,
  },
  clearScreen: false,
});
