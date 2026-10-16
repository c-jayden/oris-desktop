import type { AutomationRun } from "./api"
export const sortRuns = (runs: AutomationRun[]) => [...runs].sort((a, b) => b.started_at - a.started_at || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0))
