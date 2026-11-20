export type MiniMaxSite = "cn" | "global" | "custom"
export const siteEndpoints = {
  cn: "https://api.minimaxi.com/v1/t2a_v2",
  global: "https://api.minimax.io/v1/t2a_v2",
}
export function minimaxSite(endpoint: string): MiniMaxSite {
  try {
    const host = new URL(endpoint).hostname
    if (host === "api.minimax.io") return "global"
    if (
      ["api.minimax.cn", "api.minimaxi.com", "api-bj.minimaxi.com"].includes(
        host
      )
    )
      return "cn"
  } catch {
    /* A custom endpoint can still be edited in voice parameters. */
  }
  return "custom"
}
export function keyPage(site: MiniMaxSite) {
  return (
    "https://platform." +
    (site === "global" ? "minimax.io" : "minimax.cn") +
    "/console/keys"
  )
}
