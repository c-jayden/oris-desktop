// Regression checks for this UI module. Mock data keeps these tests separate from real services.
import { describe, expect, it } from "vitest"
import { allPermissionsGranted } from "./permission-status"
import type { PermissionReport } from "./api"

const granted: PermissionReport = {
  camera: "authorized",
  accessibility: true,
  input_monitoring: true,
  full_disk_access: "authorized",
  full_disk_detail: "",
}

describe("required permission gate", () => {
  it("requires all four current system permissions", () => {
    expect(allPermissionsGranted(granted)).toBe(true)
    expect(allPermissionsGranted(null)).toBe(false)
    expect(allPermissionsGranted({ ...granted, accessibility: false })).toBe(
      false
    )
    expect(allPermissionsGranted({ ...granted, input_monitoring: false })).toBe(
      false
    )
  })
  it.each(["unknown", "unavailable", "denied", "restricted", "not_determined"])(
    "never treats %s as authorization",
    (status) => {
      expect(allPermissionsGranted({ ...granted, camera: status })).toBe(false)
      expect(
        allPermissionsGranted({ ...granted, full_disk_access: status })
      ).toBe(false)
    }
  )
})
