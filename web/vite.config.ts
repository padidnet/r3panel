import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  plugins: [solid()],
  build: {
    target: "es2022",
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  server: {
    proxy: {
      "/v1": {
        target: "https://127.0.0.1:8443",
        changeOrigin: false,
        secure: false,
      },
    },
  },
});
