import { useLanguage } from "@/lib/use-language"
// App entry, workspace access, navigation, and shared player controls.
import { PermissionsProvider } from "@/lib/permissions"
import { WorkspaceProvider } from "@/lib/workspace"

import { DesktopWorkspace } from "@/components/workspace/desktop-workspace"
// Permissions are requested by individual features, never as a global entry gate.
export function App() {
  useLanguage()

  return (
    <PermissionsProvider>
      <WorkspaceProvider>
        <DesktopWorkspace />
      </WorkspaceProvider>
    </PermissionsProvider>
  )
}
export default App
