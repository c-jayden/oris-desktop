// Dither the final opaque RGB value at display resolution, after applying the fade.
import { useLayoutEffect, useRef, type RefObject } from "react"

const vertex = `
attribute vec2 position;
void main() { gl_Position = vec4(position, 0., 1.); }
`
const fragment = `
precision highp float;
uniform vec2 center;
uniform vec2 radius;
uniform vec3 base;
uniform vec3 tint;
uniform float strength;
void main() {
  vec2 uv = (gl_FragCoord.xy - center) / radius;
  float light = exp(-3.4 * dot(uv, uv)) * strength;
  // Fine spatial grain survives Retina compositing and modest image downscaling.
  vec2 grainCell = floor(gl_FragCoord.xy / 3.);
  float grain = fract(52.9829189 * fract(dot(grainCell, vec2(.06711056, .00583715)))) - .5;
  vec3 rgb = base + tint * light + grain * smoothstep(0., .08, light);
  float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(.06711056, .00583715))));
  gl_FragColor = vec4(floor(rgb + noise) / 255., 1.);
}
`

function smooth(start: number, end: number, time: number) {
  const t = Math.max(0, Math.min(1, (time - start) / (end - start)))
  return t * t * (3 - 2 * t)
}

export function SetupGlow({
  anchor,
  intro,
  duration,
}: {
  anchor: RefObject<HTMLSpanElement | null>
  intro: boolean
  duration: number
}) {
  const ref = useRef<HTMLCanvasElement>(null)
  useLayoutEffect(() => {
    const canvas = ref.current
    if (!canvas) return
    const gl = canvas.getContext("webgl", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: "low-power",
    })
    if (
      !gl ||
      gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT)
        ?.precision === 0
    )
      return
    const program = gl.createProgram()
    if (!program) return
    for (const [kind, source] of [
      [gl.VERTEX_SHADER, vertex],
      [gl.FRAGMENT_SHADER, fragment],
    ] as const) {
      const shader = gl.createShader(kind)
      if (!shader) {
        gl.deleteProgram(program)
        return
      }
      gl.shaderSource(shader, source)
      gl.compileShader(shader)
      gl.attachShader(program, shader)
      gl.deleteShader(shader)
    }
    gl.linkProgram(program)
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program)
      return
    }
    gl.useProgram(program)
    gl.disable(gl.DITHER)
    const buffer = gl.createBuffer()
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer)
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 3, -1, -1, 3]),
      gl.STATIC_DRAW
    )
    const position = gl.getAttribLocation(program, "position")
    gl.enableVertexAttribArray(position)
    gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0)
    const uniform = (name: string) => gl.getUniformLocation(program, name)
    const center = uniform("center"),
      radius = uniform("radius"),
      base = uniform("base"),
      tint = uniform("tint"),
      strength = uniform("strength")
    const start = performance.now()
    let frame = 0
    function draw() {
      const mark = anchor.current?.firstElementChild?.getBoundingClientRect()
      if (!canvas || !gl || !mark) return
      const ratio = window.devicePixelRatio || 1
      const width = Math.round(canvas.clientWidth * ratio),
        height = Math.round(canvas.clientHeight * ratio)
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width
        canvas.height = height
      }
      gl.viewport(0, 0, width, height)
      const t = intro ? Math.min(1, (performance.now() - start) / duration) : 1
      const grow = smooth(0, 0.26, t)
      const intensity = grow * (1 - smooth(0.64, 0.73, t)) + smooth(0.87, 1, t)
      const spread = Math.min(width * 0.78, 1000 * ratio) * (0.12 + 0.88 * grow)
      const dark = document.documentElement.classList.contains("dark")
      gl.uniform3f(base, dark ? 28 : 255, dark ? 27 : 255, dark ? 31 : 255)
      gl.uniform3f(tint, dark ? 12 : -11, dark ? 9 : -14, dark ? 19 : -4)
      gl.uniform2f(
        center,
        (mark.left + mark.width / 2) * ratio,
        height - (mark.top + mark.height / 2) * ratio
      )
      gl.uniform2f(radius, spread, spread * 0.8)
      gl.uniform1f(strength, intensity)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      canvas.style.visibility = "visible"
      if (intro && t < 1) schedule()
    }
    function schedule() {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(draw)
    }
    const resize = new ResizeObserver(schedule)
    resize.observe(canvas)
    const layout = anchor.current?.closest(".setup-layout")
    if (layout) resize.observe(layout)
    const theme = new MutationObserver(schedule)
    theme.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    })
    window.addEventListener("scroll", schedule, true)
    window.addEventListener("resize", schedule)
    schedule()
    return () => {
      cancelAnimationFrame(frame)
      resize.disconnect()
      theme.disconnect()
      window.removeEventListener("scroll", schedule, true)
      window.removeEventListener("resize", schedule)
      gl.deleteBuffer(buffer)
      gl.deleteProgram(program)
    }
  }, [anchor, intro, duration])
  return <canvas ref={ref} className="setup-glow-surface" aria-hidden="true" />
}
