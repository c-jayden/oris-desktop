// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Snapshot } from "@/lib/api"
import { SettingsPage } from "./settings"

const successMessages:string[]=[]
let snapshot: Snapshot = { ...previewSnapshot }
vi.mock("@/lib/workspace", () => ({ useWorkspace: () => ({
  snapshot, pending: new Set(), confirm: vi.fn(), saveSettings: vi.fn(),
  perform: async (_key: string, task: () => Promise<unknown>, success?:string) => { await task(); if(success)successMessages.push(success);return true },
}) }))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return { ...actual, api: { ...actual.api, test:vi.fn().mockResolvedValue("Summary provider returned a valid summary with its source ID"), removeSecret:vi.fn(), settings: vi.fn().mockResolvedValue({}), secret: vi.fn().mockResolvedValue(undefined) } }
})
afterEach(() => { cleanup(); vi.clearAllMocks();successMessages.length=0 })

it("preserves literal credential input, clears it after success and leaves blank credentials unchanged", async () => {
  snapshot = { ...previewSnapshot, secret_status: { minimax: true, summary: false }, secret_origins: { minimax: "env_file", summary: "missing" } }
  render(<SettingsPage initialSection="voice" />)
  const input = screen.getByLabelText("API Key")
  expect(input).toHaveValue("")
  expect(input).toBeEnabled()
  fireEvent.change(input, { target: { value: " fixture ' quote $value \\ key " } })
  fireEvent.click(screen.getByRole("button", { name: "保存声音设置" }))
  await waitFor(() => expect(api.secret).toHaveBeenCalledWith("minimax", " fixture ' quote $value \\ key "))
  await waitFor(() => expect(input).toHaveValue(""))
  fireEvent.click(screen.getByRole("button", { name: "保存声音设置" }))
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(2))
  expect(api.secret).toHaveBeenCalledTimes(1)
})

it("shows process credentials as read-only without revealing their value", () => {
  snapshot = { ...previewSnapshot, secret_status: { minimax: true, summary: false }, secret_origins: { minimax: "process_env", summary: "missing" } }
  render(<SettingsPage initialSection="voice" />)
  expect(screen.getByLabelText("API Key")).toBeDisabled()
  expect(screen.getByLabelText("API Key")).toHaveValue("")
  expect(screen.getByText(/由启动进程的环境变量提供/)).toBeVisible()
})

it("keeps summary settings concise without removing credentials or testing unsaved drafts", async () => {
 snapshot={...previewSnapshot,secret_status:{minimax:false,summary:true},secret_origins:{minimax:"missing",summary:"env_file"},settings:{...previewSnapshot.settings,summary:{base_url:"https://saved.example.test/v1",model:"saved-model"}}}
 const {container}=render(<SettingsPage initialSection="summary" />)
 expect(screen.getByRole("button",{name:"保存设置"})).toBeVisible()
 expect(screen.queryByRole("button",{name:"移除保存的密钥"})).toBeNull()
 expect(container.textContent).not.toMatch(/\.env|config\.toml|环境变量/)
 expect(screen.getByText("留空保留已有密钥。")).toBeVisible()
 fireEvent.change(screen.getByLabelText("模型"),{target:{value:"unsaved-model"}})
 fireEvent.click(screen.getByRole("button",{name:/^测试配置$/}))
 await waitFor(()=>expect(api.test).toHaveBeenCalledWith("summary"))
 expect(api.settings).not.toHaveBeenCalled();expect(api.secret).not.toHaveBeenCalled();expect(api.removeSecret).not.toHaveBeenCalled()
 expect(successMessages).toContain("配置测试成功")
})

it.each(["env_file", "keychain", "windows_dpapi"])("keeps saved voice credentials editable without a removal entry for %s", origin => {
 snapshot={...previewSnapshot,secret_status:{minimax:true,summary:false},secret_origins:{minimax:origin,summary:"missing"}}
 render(<SettingsPage initialSection="voice" />)
 expect(screen.queryByRole("button",{name:"移除保存的密钥"})).toBeNull()
 expect(screen.getByLabelText("API Key")).toBeEnabled()
 expect(screen.getByRole("button",{name:"保存声音设置"})).toBeVisible()
 expect(api.removeSecret).not.toHaveBeenCalled()
 expect(api.secret).not.toHaveBeenCalled()
})
