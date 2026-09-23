// Choose an app by its local display name; keep bundle IDs out of the main form.
import { useEffect, useMemo, useState } from "react"
import { AppWindow } from "lucide-react"
import { api, type NotificationApp } from "@/lib/api"
import {
  appSearchTerms,
  appMatchRank,
  normalizeAppQuery,
} from "@/lib/app-search"
import { Input } from "@/components/ui/input"
import { Button } from "@/components/ui/button"

function AppIcon({ app }: { app: NotificationApp }) {
  const [failed, setFailed] = useState(false)
  return app.icon?.startsWith("data:image/png;base64,") && !failed ? (
    <img
      className="app-picker-icon"
      src={app.icon}
      alt=""
      draggable={false}
      onError={() => setFailed(true)}
    />
  ) : (
    <AppWindow className="app-picker-icon" aria-hidden="true" />
  )
}
export function AppPicker({
  value,
  onSelect,
  selectedApp,
  excluded,
}: {
  value: string
  onSelect: (app: NotificationApp) => void
  selectedApp?: NotificationApp
  excluded: string[]
}) {
  const [apps, setApps] = useState<NotificationApp[]>([])
  const [query, setQuery] = useState("")
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    void api
      .notificationApps()
      .then((items) => {
        if (active) setApps(items)
      })
      .catch(() => {
        if (active)
          setError(
            "无法读取应用列表，请稍后重试，或在更多设置中手动填写应用标识。"
          )
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [])
  const indexedApps = useMemo(
    () => apps.map((app) => ({ app, terms: appSearchTerms(app) })),
    [apps]
  )
  const normalizedQuery = normalizeAppQuery(query)
  const choices = indexedApps
    .map(({ app, terms }) => ({
      app,
      rank: appMatchRank(terms, normalizedQuery),
    }))
    .filter(({ rank }) => Number.isFinite(rank))
    .sort(
      (a, b) => a.rank - b.rank || a.app.name.localeCompare(b.app.name, "zh-CN")
    )
    .map(({ app }) => app)
  return (
    <div className="app-picker">
      <p className="text-sm font-medium">选择应用</p>
      <Input
        aria-label="搜索应用"
        placeholder="搜索名称、拼音或首字母"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className="app-picker-list" aria-label="通知应用">
        {choices.map((app) => (
          <Button
            key={app.bundle_id}
            type="button"
            variant={value === app.bundle_id ? "secondary" : "ghost"}
            className="app-picker-option justify-start"
            aria-pressed={value === app.bundle_id}
            disabled={excluded.includes(app.bundle_id)}
            onClick={() => onSelect(app)}
          >
            <AppIcon app={app} />
            <span className="truncate">{app.name}</span>
            {excluded.includes(app.bundle_id) && (
              <span className="ml-auto text-xs">已添加</span>
            )}
          </Button>
        ))}
        {!choices.length && (
          <p className="form-hint">
            {loading
              ? "正在读取应用列表…"
              : "没有找到应用。可换个名称搜索，或在更多设置中手动填写。"}
          </p>
        )}
      </div>
      {value && (
        <p className="form-hint">
          已选择：
          {apps.find((app) => app.bundle_id === value)?.name ||
            (selectedApp?.bundle_id === value ? selectedApp.name : undefined) ||
            value}
        </p>
      )}
      {error && <p className="form-hint">{error}</p>}
    </div>
  )
}
