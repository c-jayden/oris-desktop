// One shared rule for the permission screen: all required checks must pass.
import type { PermissionReport } from "@/lib/api"

export function allPermissionsGranted(report: PermissionReport | null) {
  return (
    report?.camera === "authorized" &&
    report.accessibility === true &&
    report.input_monitoring === true &&
    report.full_disk_access === "authorized"
  )
}
