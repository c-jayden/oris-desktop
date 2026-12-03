// Select an existing identity; never create certificates or weaken Keychain rules.
import { spawnSync } from "node:child_process"
export function signingIdentity() {
  const configured =
    process.env.ORIS_DEV_SIGNING_IDENTITY || process.env.APPLE_SIGNING_IDENTITY
  if (configured === "-" && process.env.ORIS_ALLOW_ADHOC_SIGN === "1") {
    return "-"
  }
  const listing = spawnSync(
    "security",
    ["find-identity", "-v", "-p", "codesigning"],
    { encoding: "utf8" }
  )
  if (listing.status !== 0)
    throw new Error("Cannot read code signing identities from Keychain.")
  const identities = [
    ...listing.stdout.matchAll(/\)\s+([A-F0-9]{40})\s+"([^"]+)"/g),
  ].map((match) => ({ hash: match[1], name: match[2] }))
  const matches = identities.filter((item) =>
    configured
      ? item.hash === configured || item.name === configured
      : item.name.startsWith("Apple Development:")
  )
  if (matches.length !== 1)
    throw new Error(
      "Choose one existing code signing certificate with ORIS_DEV_SIGNING_IDENTITY or APPLE_SIGNING_IDENTITY. No certificate will be created automatically."
    )
  return matches[0].hash
}
