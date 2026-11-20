import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Select the current page after connection, loading and history-access checks.
import { HistoryLock } from "@/components/oris/history-lock"
import type { ReviewDraft } from "@/components/oris/mail-review"
import { Button } from "@/components/ui/button"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import { Skeleton } from "@/components/ui/skeleton"
import { useSetupNavigation } from "@/lib/setup-navigation"
import { useWorkspace } from "@/lib/workspace"
import { AutomationsPage } from "@/pages/automations"
import { ConnectionsPage } from "@/pages/connections"
import { InboxPage } from "@/pages/inbox"
import { RemindersPage } from "@/pages/reminders"
import { SettingsPage } from "@/pages/settings"
import { CircleAlert } from "lucide-react"

export function WorkspaceContent({
  navigation,
  reviewResume,
  setReviewResume,
  setSourceDialogOpen,
}: {
  navigation: ReturnType<typeof useSetupNavigation>
  reviewResume: ReviewDraft | null
  setReviewResume: (draft: ReviewDraft) => void
  setSourceDialogOpen: (open: boolean) => void
}) {
  useLanguage()
  const { snapshot, loading, ready, refresh } = useWorkspace()
  const { route, navigate, startSetup, cancelSetup } = navigation
  const locked = snapshot.history_lock.locked
  return (
    <>
      {loading ? (
        <div className="content-page flex flex-col gap-6">
          <Skeleton className="h-8 w-48" />
          <Skeleton className="h-24 w-full" />
          <Skeleton className="h-24 w-full" />
          <span className="sr-only" role="status">
            {t("正在读取本机状态")}
          </span>
        </div>
      ) : !ready ? (
        <Empty className="empty-panel">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <CircleAlert />
            </EmptyMedia>
            <EmptyTitle>{t("暂时无法连接本机服务")}</EmptyTitle>
            <EmptyDescription>
              {t("配置和消息尚未读取。可以重试连接，上方提示会保留具体原因。")}
            </EmptyDescription>
          </EmptyHeader>
          <Button
            variant="outline"
            onClick={() => {
              void refresh()
            }}
          >
            {t("重新连接")}
          </Button>
        </Empty>
      ) : locked ? (
        <HistoryLock />
      ) : route.page === "inbox" ? (
        <InboxPage
          key={route.key}
          initialJobId={
            route.section.startsWith("job:")
              ? route.section.slice(4)
              : undefined
          }
          navigate={navigate}
          onSetupStart={startSetup}
        />
      ) : route.page === "history" ? (
        <InboxPage
          key={route.key}
          history
          navigate={navigate}
          initialJobId={
            route.section.startsWith("job:")
              ? route.section.slice(4)
              : undefined
          }
        />
      ) : route.page === "connections" ? (
        <ConnectionsPage
          onConfigureSms={() => navigate("settings", "summary")}
          reviewResume={reviewResume}
          onConfigureReview={(draft) => {
            setReviewResume(draft)
            navigate("settings", "summary-review")
          }}
          onReviewDraftChange={setReviewResume}
          onViewReviewSummary={(id) => {
            void refresh().then((ok) => {
              if (ok) navigate("inbox", `job:${id}`)
            })
          }}
          key={route.key}
          initialSection={route.section}
          onBlockingChange={setSourceDialogOpen}
        />
      ) : route.page === "reminders" ? (
        <RemindersPage />
      ) : route.page === "automations" ? (
        <AutomationsPage />
      ) : (
        <SettingsPage
          onOpenGuide={() => navigate("guide")}
          guideStep={route.setup?.stepId}
          onReturnToReview={
            reviewResume
              ? () => navigate("connections", "mail-review")
              : undefined
          }
          key={route.key}
          initialSection={route.section}
          onSectionChange={cancelSetup}
        />
      )}
    </>
  )
}
