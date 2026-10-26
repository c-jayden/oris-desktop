import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Display Service playback state and send player actions; audio does not play in React.
import { Button } from "@/components/ui/button"
import { api } from "@/lib/api"
import { playbackTime } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import {
  LoaderCircle,
  Pause,
  Play,
  SkipForward,
  Square,
  Volume2,
} from "lucide-react"

// Show and control the one backend player shared by all pages.
export function PlayerBar({ openSettings }: { openSettings: () => void }) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const { playback, settings } = snapshot
  const current = snapshot.jobs.find((job) => job.id === playback.job_id)
  const playing = playback.status === "playing"
  const paused = playback.status === "paused"
  const busy = pending.has("player")
  const hasAudio = playing || paused
  const hasActive = Boolean(playback.job_id) || hasAudio
  const queueCount =
    snapshot.counts?.queued ??
    snapshot.jobs.filter((job) =>
      ["pending_summary", "queued", "synthesizing"].includes(job.status)
    ).length
  const progress = playback.duration_ms
    ? Math.min(100, (playback.elapsed_ms / playback.duration_ms) * 100)
    : 0
  const act = (action: "pause" | "resume" | "stop" | "skip") => {
    void perform("player", () => api.player(action))
  }
  return (
    <footer className="player-bar" aria-label={t("播放控制")}>
      <div className="player-controls">
        <Button
          size="icon"
          variant={hasAudio ? "default" : "secondary"}
          disabled={!hasAudio || busy}
          aria-label={playing ? t("暂停播放") : t("继续播放")}
          onClick={() => act(playing ? "pause" : "resume")}
        >
          {busy ? (
            <LoaderCircle className="animate-spin" />
          ) : playing ? (
            <Pause />
          ) : (
            <Play />
          )}
        </Button>
      </div>
      <div className="player-copy">
        <div className="player-title">
          {(!snapshot.history_lock.locked && current?.title) ||
            (settings.muted
              ? t("ORIS 已静音")
              : settings.paused
                ? t("自动播报已暂停")
                : settings.quiet
                  ? t("勿扰中，消息会替你留好")
                  : t("ORIS 随时待命"))}
        </div>
        <div className="player-meta">
          {playback.status === "synthesizing"
            ? t("正在生成语音…")
            : hasAudio
              ? `${paused ? t("已暂停") : t("正在播放")} · ${playbackTime(playback.elapsed_ms)}${playback.duration_ms ? ` / ${playbackTime(playback.duration_ms)}` : ""}`
              : queueCount > 0
                ? t("{0} 条消息等待播报", [queueCount])
                : t("没有正在播放的消息")}
        </div>
        {hasAudio && (
          <div
            className="player-track"
            role="progressbar"
            aria-label={t("播放进度")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(progress)}
          >
            <div
              className="player-progress"
              style={{ width: `${progress}%` }}
            />
          </div>
        )}
      </div>
      <div className="player-controls">
        <Button
          size="icon"
          variant="ghost"
          aria-label={t("停止播放")}
          disabled={!hasActive || busy}
          onClick={() => act("stop")}
        >
          <Square />
        </Button>
        <Button
          size="icon"
          variant="ghost"
          aria-label={t("跳过当前消息")}
          disabled={!hasActive || busy}
          onClick={() => act("skip")}
        >
          <SkipForward />
        </Button>
      </div>
      <Button
        variant="ghost"
        size="sm"
        className="player-device"
        onClick={openSettings}
        disabled={snapshot.history_lock.locked}
        tooltip={t("设置声音与输出设备")}
        aria-label={t("设置声音与输出设备")}
      >
        <Volume2 data-icon="inline-start" />
        {settings.output_device === "default" ? t("系统输出") : t("音频输出")}
      </Button>
    </footer>
  )
}
