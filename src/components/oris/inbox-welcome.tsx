import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Present the next incomplete setup step before the user has a working message flow.
import { BusyButton } from "@/components/oris/form-controls"
import { PixelCore } from "@/components/oris/pixel-core"
import { Button } from "@/components/ui/button"
import { setupSteps } from "@/lib/onboarding"
import { cn } from "@/lib/utils"
import { useWorkspace } from "@/lib/workspace"
import { ArrowRight, Check } from "lucide-react"

// Guide the speaking mode, voice, and sources without requiring a camera.
export function Welcome({
  navigate,
  onSetupStart,
}: {
  navigate: (page: string, section?: string) => void
  onSetupStart?: (index: number) => void
}) {
  useLanguage()

  const { snapshot, pending, saveSettings } = useWorkspace()
  const steps = setupSteps(snapshot)
  const nextIndex = steps.findIndex(
    (step) => !step.completed && step.id !== "sources"
  )
  const nextStep = steps[nextIndex]
  const openStep = (index: number) =>
    onSetupStart
      ? onSetupStart(index)
      : navigate(steps[index].page, steps[index].section)
  return (
    <div className="welcome-panel">
      <div className="welcome-intro">
        <PixelCore large />
        <div className="welcome-copy">
          <h2>{t("在你需要时，轻声提醒。")}</h2>
          <p>
            {t(
              "把消息交给 ORIS。离开时替你留好，回来后，把值得关注的事情说给你听。"
            )}
          </p>
        </div>
      </div>
      <div className="welcome-steps">
        {steps.map((step, index) => (
          <button
            className="welcome-step"
            key={step.title}
            onClick={() => openStep(index)}
          >
            <span className={cn("step-number", step.completed && "complete")}>
              {step.completed ? <Check /> : index + 1}
            </span>
            <span className="step-copy">
              <strong>{step.title}</strong>
              <small>{step.description}</small>
            </span>
            <ArrowRight />
          </button>
        ))}
      </div>
      <div className="flex items-center gap-3">
        {nextStep && (
          <Button onClick={() => openStep(nextIndex)}>
            {t("继续配置")}
            <ArrowRight data-icon="inline-end" />
          </Button>
        )}
        <BusyButton
          variant={nextStep ? "ghost" : "default"}
          busy={pending.has("settings")}
          onClick={() => {
            void saveSettings({ onboarding_completed: true })
          }}
        >
          {nextStep ? t("先查看待播消息") : t("完成设置，查看待播消息")}
        </BusyButton>
      </div>
    </div>
  )
}
