// A workspace password is independent of whether ORIS can speak in the background.
import { useState } from "react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { Button } from "@/components/ui/button"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { BusyButton, TextField } from "@/components/oris/form-controls"

export function HistoryLockSettings() {
  const { snapshot, perform, pending, confirm } = useWorkspace()
  const [password, setPassword] = useState("")
  const [repeated, setRepeated] = useState("")
  const [error, setError] = useState("")
  return (
    <section className="flex flex-col gap-4">
      <h3 className="section-heading">客户端密码</h3>
      <p className="section-description">{snapshot.history_lock.enabled ? "已启用客户端锁。" : "尚未设置客户端密码。"} 密码保护消息、历史和设置的查看。自动播报不等待客户端解锁；摄像头识别到已录入的主人也可以解锁。系统锁屏时停止声音。</p>
      <form className="flex flex-col gap-4" onSubmit={(event) => {
        event.preventDefault()
        if (password !== repeated) { setError("两次输入的密码不一致。"); return }
        setError("")
        void perform("history-password", () => api.configureHistoryPassword(password), "客户端密码已保存").then((ok) => {
          if (ok) { setPassword(""); setRepeated("") }
        })
      }}>
        <TextField label={snapshot.history_lock.enabled ? "新密码" : "设置密码"} type="password" autoComplete="new-password" minLength={8} maxLength={256} required value={password} onChange={(event) => setPassword(event.target.value)} description="8–256 个字符。此密码仅用于 ORIS，不是系统账户密码。" />
        <TextField label="再次输入密码" type="password" autoComplete="new-password" minLength={8} maxLength={256} required value={repeated} onChange={(event) => setRepeated(event.target.value)} />
        {error && <Alert variant="destructive"><AlertDescription role="alert">{error}</AlertDescription></Alert>}
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("history-password")}>保存客户端密码</BusyButton>
          {snapshot.history_lock.enabled && <Button type="button" variant="outline" onClick={() => void perform("history-lock", api.lockHistory)}>立即锁定</Button>}
          {snapshot.history_lock.enabled && <Button type="button" variant="ghost" onClick={() => confirm({ title: "移除客户端密码？", description: "之后打开 ORIS 将直接显示消息和设置。", label: "移除密码", destructive: true, onConfirm: () => api.configureHistoryPassword("") })}>移除密码</Button>}
        </div>
      </form>
    </section>
  )
}
