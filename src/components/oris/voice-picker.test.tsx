// @vitest-environment jsdom
import { afterAll, afterEach, beforeAll, expect, it, vi } from "vitest"
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, type Voice } from "@/lib/api"
import { VoicePicker } from "./voice-picker"
vi.mock("@/lib/api", async original => {
 const actual = await original<typeof import("@/lib/api")>()
 return {...actual, api:{...actual.api, voices:vi.fn()}}
})
beforeAll(()=>{Element.prototype.scrollIntoView=vi.fn();vi.stubGlobal("ResizeObserver",class {observe(){} unobserve(){} disconnect(){}})})
afterAll(()=>vi.unstubAllGlobals())
afterEach(async()=>{cleanup();vi.resetAllMocks();await new Promise(resolve=>setTimeout(resolve,0))})
const voices:Voice[]=[{id:"system",name:"温和女声",description:["清晰自然","适合讲述"],kind:"system"},{id:"clone-1",name:"我的音色",description:[],kind:"cloning"},{id:"generated-1",name:"生成声音",description:[],kind:"generation"}]
function picker(onChange=vi.fn(),value="saved") {return <VoicePicker value={value} onChange={onChange} configured addressChanged={false} />}
it("offers only system voices and changes only on explicit selection",async()=>{
 vi.mocked(api.voices).mockResolvedValue(voices);const change=vi.fn();render(picker(change))
 await waitFor(()=>expect(screen.getByRole("combobox",{name:"音色"})).toBeEnabled())
 expect(change).not.toHaveBeenCalled();expect(screen.getByRole("combobox")).toHaveTextContent("已保存的音色")
 expect(screen.getByRole("button",{name:"刷新音色"}).closest(".field-choice-action")).toBe(screen.getByRole("combobox").parentElement)
 act(()=>screen.getByRole("combobox").focus())
 fireEvent.keyDown(screen.getByRole("combobox"),{key:"ArrowDown"})
 expect(screen.queryByRole("option",{name:/生成声音|我的音色/})).toBeNull()
 fireEvent.click(await screen.findByRole("option",{name:"温和女声"}))
 expect(change).toHaveBeenCalledWith("system")
 expect(screen.queryByText("自定义音色")).toBeNull()
})
it("preserves a saved voice through loading, failure and retry",async()=>{
 let reject!:(error:Error)=>void
 vi.mocked(api.voices).mockReturnValueOnce(new Promise((_,fail)=>{reject=fail})).mockResolvedValueOnce(voices)
 const change=vi.fn();render(picker(change))
 expect(screen.getByRole("combobox")).toBeDisabled();expect(screen.getByRole("combobox")).toHaveTextContent("已保存的音色")
 reject(new Error("Provider returned HTTP 401"))
 expect(await screen.findByRole("alert")).toHaveTextContent("当前选择已保留")
 expect(screen.getByRole("combobox")).toHaveTextContent("已保存的音色")
 fireEvent.click(screen.getByRole("button",{name:"刷新音色"}))
 await waitFor(()=>expect(screen.getByRole("combobox")).toBeEnabled());expect(api.voices).toHaveBeenCalledTimes(2);expect(change).not.toHaveBeenCalled()
})
it("distinguishes an empty account from missing credentials and unsaved address changes",async()=>{
 vi.mocked(api.voices).mockResolvedValue([]);const change=vi.fn();const view=render(picker(change))
 expect(await screen.findByText("未查询到系统音色，当前选择已保留。")).toBeVisible();expect(change).not.toHaveBeenCalled()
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
 await screen.findByText("未查询到系统音色，当前选择已保留。")
 finish(voices);await Promise.resolve()
 expect(screen.getByRole("combobox")).toBeDisabled();expect(screen.getByText("未查询到系统音色，当前选择已保留。")).toBeVisible()
})

it("keeps option labels name-only and describes focused voices without blocking selection",async()=>{
 vi.mocked(api.voices).mockResolvedValue([...voices,{id:"no-description",name:"无描述音色",description:[],kind:"system"}])
 const change=vi.fn();render(picker(change))
 await waitFor(()=>expect(screen.getByRole("combobox")).toBeEnabled())
 act(()=>screen.getByRole("combobox").focus())
 fireEvent.keyDown(screen.getByRole("combobox"),{key:"ArrowDown"})
 await waitFor(()=>expect(screen.getByRole("option",{name:/^已保存的音色/})).toHaveFocus())
 const named=await screen.findByRole("option",{name:"温和女声"})
 expect(named).toHaveTextContent(/^温和女声$/)
 act(()=>named.focus())
 expect(await screen.findByRole("tooltip",{hidden:true})).toHaveTextContent("清晰自然")
 expect(screen.getByRole("tooltip",{hidden:true})).toHaveTextContent("适合讲述")
 expect(named).toHaveFocus()
 const empty=screen.getByRole("option",{name:"无描述音色"});act(()=>empty.focus())
 await waitFor(()=>expect(screen.queryByRole("tooltip",{hidden:true})).toBeNull())
 fireEvent.click(empty);expect(change).toHaveBeenCalledWith("no-description")
 await waitFor(()=>expect(screen.queryByRole("listbox")).toBeNull())
})
it("keeps unnamed system voices selectable without exposing IDs as ordinary option names",async()=>{
 vi.mocked(api.voices).mockResolvedValue([{id:"opaque-system-id",name:"",description:[],kind:"system"}])
 const change=vi.fn();render(picker(change))
 await waitFor(()=>expect(screen.getByRole("combobox")).toBeEnabled())
 act(()=>screen.getByRole("combobox").focus())
 fireEvent.keyDown(screen.getByRole("combobox"),{key:"ArrowDown"})
 await waitFor(()=>expect(screen.getByRole("option",{name:/^已保存的音色/})).toHaveFocus())
 fireEvent.click(await screen.findByRole("option",{name:"未命名音色 1"}));expect(change).toHaveBeenCalledWith("opaque-system-id")
})
