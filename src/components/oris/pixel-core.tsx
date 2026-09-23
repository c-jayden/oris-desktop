// Draw the same pixel ring used by the app and menu-bar icons.
import type { CSSProperties } from "react"
import { cn } from "@/lib/utils"
import mark from "@/assets/oris-mark.json"

// The right arc is bright and dense; the left edge fades into scattered pixels.
const cells = mark.rows.flatMap((row, y) =>
  Array.from(row).flatMap((value, x) =>
    value === "." ? [] : [{ x, y, intensity: Number(value) }]
  )
)
const size = mark.rows.length * mark.pitch

export function PixelCore({
  state = "idle",
  large = false,
}: {
  state?: string
  large?: boolean
}) {
  return (
    <svg
      className={cn("pixel-core", large && "pixel-core-large")}
      data-state={state}
      viewBox={`0 0 ${size} ${size}`}
      aria-hidden="true"
      focusable="false"
    >
      {cells.map(({ x, y, intensity }) => {
        const opacity = 0.22 + intensity * 0.085
        return (
          <rect
            key={`${x}-${y}`}
            x={x * mark.pitch}
            y={y * mark.pitch}
            width={mark.pixel}
            height={mark.pixel}
            fill="currentColor"
            style={
              {
                "--pixel-opacity": opacity,
                opacity,
                color: `color-mix(in srgb, var(--pixel-core-color), var(--pixel-core-highlight) ${Math.round(((intensity - 1) / 8) * 70)}%)`,
                animationDelay: `${((x + y * 3) % 17) * -0.14}s`,
              } as CSSProperties
            }
          />
        )
      })}
    </svg>
  )
}
