import { installImeKeyboardGuard } from "@/lib/ime-keyboard"
// Mount the React app and apply its shared theme.
import { StrictMode } from "react"
import { createRoot } from "react-dom/client"

import "./index.css"
import App from "./App.tsx"
import { ThemeProvider } from "@/components/theme-provider.tsx"

const removeImeGuard = installImeKeyboardGuard()
if (import.meta.hot) import.meta.hot.dispose(removeImeGuard)

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ThemeProvider>
      <App />
    </ThemeProvider>
  </StrictMode>
)
