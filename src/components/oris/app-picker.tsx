import { systemText, t, appLocale } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Choose an app by its local display name; keep bundle IDs out of the main form.
import { useEffect, useMemo, useState } from "react"
import { AppWindow, Check } from "lucide-react"
import { api, type NotificationApp } from "@/lib/api"
import {
  appSearchTerms,
  appMatchRank,
  normalizeAppQuery,
} from "@/lib/app-search"
import { Input } from "@/components/ui/input"
import { Button } from "@/components/ui/button"

function AppIcon({ app }: { app: NotificationApp }) {
  useLanguage()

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
  values,
}: {
  value: string
  onSelect: (app: NotificationApp) => void
  selectedApp?: NotificationApp
  values?: string[]
  excluded: string[]
}) {
  useLanguage()

  const [apps, setApps] = useState<NotificationApp[]>([])
  const [query, setQuery] = useState("")
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState("")
  const [attempt, setAttempt] = useState(0)
  const selected = values ?? (value ? [value] : [])
  useEffect(() => {
    let active = true
    void api
      .notificationApps()
      .then((items) => {
        if (active) setApps(items)
      })
      .catch(() => {
        if (active) setError(t("无法读取系统应用列表，请重试。"))
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [attempt])
  const indexedApps = useMemo(
    () => apps.map((app) => ({ app, terms: appSearchTerms(app) })),
    [apps]
  )
  const normalizedQuery = normalizeAppQuery(query)
  const choices = useMemo(
    () =>
      indexedApps
        .map(({ app, terms }) => ({
          app,
          rank: appMatchRank(terms, normalizedQuery),
        }))
        .filter(({ rank }) => Number.isFinite(rank))
        .sort(
          (a, b) =>
            a.rank - b.rank || a.app.name.localeCompare(b.app.name, appLocale())
        )
        .map(({ app }) => app),
    [indexedApps, normalizedQuery]
  )
  return (
    <div className="app-picker">
      <p className="text-sm font-medium">{t("选择应用")}</p>
      <Input
        aria-label={t("搜索应用")}
        placeholder={t("搜索名称、拼音或首字母")}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className="app-picker-list" aria-label={t("通知应用")}>
        {choices.map((app) => (
          <Button
            key={app.bundle_id}
            type="button"
            variant={selected.includes(app.bundle_id) ? "secondary" : "ghost"}
            className="app-picker-option justify-start"
            aria-pressed={selected.includes(app.bundle_id)}
            disabled={excluded.includes(app.bundle_id)}
            onClick={() => onSelect(app)}
          >
            <AppIcon app={app} />
            <span className="truncate">{app.name}</span>
            {selected.includes(app.bundle_id) && (
              <Check className="ml-auto size-4" aria-hidden="true" />
            )}
            {excluded.includes(app.bundle_id) && (
              <span className="ml-auto text-xs">{t("已添加")}</span>
            )}
          </Button>
        ))}
        {!choices.length && (
          <p className="form-hint">
            {loading
              ? t("正在读取应用列表…")
              : t("没有找到应用，请换个名称搜索，或确认应用已安装。")}
          </p>
        )}
      </div>
      {values && (
        <p className="form-hint">
          {t("已选择 {0} 个应用，可多选。", [values.length])}
        </p>
      )}
      {!values && value && (
        <p className="form-hint">
          {t("已选择：")}
          {apps.find((app) => app.bundle_id === value)?.name ||
            (selectedApp?.bundle_id === value ? selectedApp.name : undefined) ||
            value}
        </p>
      )}
      {error && (
        <div>
          <p className="form-hint" role="alert">
            {systemText(error)}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              setLoading(true)
              setError("")
              setAttempt((n) => n + 1)
            }}
          >
            {t("重新读取应用列表")}
          </Button>
        </div>
      )}
    </div>
  )
}
