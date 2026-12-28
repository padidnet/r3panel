import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  base: process.env.R3PANEL_BASE ?? "/r3panel/",
  plugins: [solid()],
  build: {
    outDir: process.env.R3PANEL_DEMO_OUT ?? "../dist-demo",
    emptyOutDir: true,
    target: "es2022",
    sourcemap: false,
    assetsInlineLimit: 0,
    rollupOptions: {
      input: "demo.html",
    },
  },
  worker: {
    format: "es",
  },
  optimizeDeps: {
    exclude: ["unkernel"],
  },
});
