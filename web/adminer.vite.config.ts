import { fileURLToPath } from "node:url";
import { resolve } from "node:path";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

const root = fileURLToPath(new URL(".", import.meta.url));

export default defineConfig({
  plugins: [solid()],
  publicDir: false,
  build: {
    target: "es2022",
    sourcemap: false,
    minify: false,
    outDir: resolve(root, "../scripts"),
    emptyOutDir: false,
    cssCodeSplit: false,
    lib: {
      entry: resolve(root, "src/adminer/main.tsx"),
      formats: ["iife"],
      name: "R3PanelAdminer",
      fileName: () => "adminer.js",
      cssFileName: "adminer",
    },
    rollupOptions: {
      output: {
        inlineDynamicImports: true,
      },
    },
  },
});
