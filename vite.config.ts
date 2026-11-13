// Configure the React dev server, Tailwind, and frontend tooling.
import path from "path"
import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

// https://vite.dev/config/
export default defineConfig({
  clearScreen: false,
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },
  build: {
    rolldownOptions: {
      output: {
        // Preserve module initialization order while keeping vendor code out of one large chunk.
        strictExecutionOrder: true,
        codeSplitting: {
          groups: [
            {
              name: "phonetic-search",
              test: /[\\/]pinyin-pro[\\/]/,
              priority: 20,
            },
            {
              name: "react",
              test: /[\\/](?:react|react-dom|scheduler)[\\/]/,
              priority: 20,
            },
            {
              name: "ui",
              test: /[\\/](?:@radix-ui|radix-ui|lucide-react|@floating-ui)[\\/]/,
              priority: 10,
            },
            { name: "vendor", test: /node_modules/, priority: 0 },
          ],
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**", "**/.release-builds/**"],
    },
  },
})
