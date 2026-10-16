// @vitest-environment jsdom
import { afterEach, beforeAll, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, type Voice } from "@/lib/api"
import { VoicePicker } from "./voice-picker"
vi.mock("@/lib/api", async original => {
 const actual = await original<typeof import("@/lib/api")>()
 return {...actual, api:{...actual.api, voices:vi.fn()}}
})
beforeAll(()=>{Element.prototype.scrollIntoView=vi.fn()})
afterEach(()=>{cleanup();vi.resetAllMocks()})
const voices:Voice[]=[{id:"system",name:"温和女声",description:"清晰自然",kind:"system"},{id:"clone-1",name:"我的音色",description:"",kind:"cloning"},{id:"generated-1",name:"生成声音",description:"",kind:"generation"}]
function picker(onChange=vi.fn(),value="saved") {return <VoicePicker value={value} onChange={onChange} configured addressChanged={false} />}
it("loads real categories and changes only on an explicit selection",async()=>{
 vi.mocked(api.voices).mockResolvedValue(voices);const change=vi.fn();render(picker(change))
 await waitFor(()=>expect(screen.getByRole("combobox",{name:"音色"})).toBeEnabled())
 expect(change).not.toHaveBeenCalled();expect(screen.getByRole("combobox")).toHaveTextContent("saved")
 fireEvent.keyDown(screen.getByRole("combobox"),{key:"ArrowDown"})
 expect(await screen.findByRole("option",{name:"生成声音 · 生成"})).toBeVisible()
 fireEvent.click(screen.getByRole("option",{name:"我的音色 · 克隆"}))
 expect(change).toHaveBeenCalledWith("clone-1")
 expect(screen.queryByText("自定义音色")).toBeNull()
})
it("preserves a saved voice through loading, failure and retry",async()=>{
 let reject!:(error:Error)=>void
 vi.mocked(api.voices).mockReturnValueOnce(new Promise((_,fail)=>{reject=fail})).mockResolvedValueOnce(voices)
 const change=vi.fn();render(picker(change))
 expect(screen.getByRole("combobox")).toBeDisabled();expect(screen.getByRole("combobox")).toHaveTextContent("saved")
 reject(new Error("Provider returned HTTP 401"))
 expect(await screen.findByRole("alert")).toHaveTextContent("当前选择已保留")
 expect(screen.getByRole("combobox")).toHaveTextContent("saved")
 fireEvent.click(screen.getByRole("button",{name:"刷新音色"}))
 await waitFor(()=>expect(screen.getByRole("combobox")).toBeEnabled());expect(api.voices).toHaveBeenCalledTimes(2);expect(change).not.toHaveBeenCalled()
})
it("distinguishes an empty account from missing credentials and unsaved address changes",async()=>{
 vi.mocked(api.voices).mockResolvedValue([]);const change=vi.fn();const view=render(picker(change))
 expect(await screen.findByText("账号暂无可用音色，当前选择已保留。")).toBeVisible();expect(change).not.toHaveBeenCalled()
 view.rerender(<VoicePicker key="missing" value="saved" onChange={change} configured={false} addressChanged={false} />)
 expect(screen.getByText("保存 API Key 后加载可用音色。")).toBeVisible();expect(api.voices).toHaveBeenCalledTimes(1)
 view.rerender(<VoicePicker key="changed" value="saved" onChange={change} configured addressChanged />)
 expect(screen.getByRole("button",{name:"刷新音色"})).toBeDisabled();expect(screen.getByText("请先保存服务地址，再刷新音色。")).toBeVisible()
})
it("ignores a late result from a previous provider or credential context",async()=>{
 let finish!:(voices:Voice[])=>void
 vi.mocked(api.voices).mockReturnValueOnce(new Promise(resolve=>{finish=resolve})).mockResolvedValueOnce([])
 const view=render(<VoicePicker key="old" value="saved" onChange={vi.fn()} configured addressChanged={false} />)
 view.rerender(<VoicePicker key="new" value="saved" onChange={vi.fn()} configured addressChanged={false} />)
 await screen.findByText("账号暂无可用音色，当前选择已保留。")
 finish(voices);await Promise.resolve()
 expect(screen.getByRole("combobox")).toBeDisabled();expect(screen.getByText("账号暂无可用音色，当前选择已保留。")).toBeVisible()
})
