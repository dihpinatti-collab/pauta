import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    // Várias páginas: a janela principal, o flyout da bandeja e a barra mínima.
    rollupOptions: {
      input: {
        main: "index.html",
        flyout: "flyout.html",
        minibar: "minibar.html",
      },
    },
  },
});
