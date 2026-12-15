import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The UI is bundled into the desktop app. `npm run dev` serves it in a plain
// browser with an in-memory demo standing in for the app (see src/demo.ts).
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    sourcemap: false,
  },
  test: {
    environment: "node",
  },
});
