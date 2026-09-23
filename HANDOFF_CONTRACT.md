# ORIS implementation contract

User instruction: finish code and static review only. Do not start the app, run tests/builds, request camera access, read actual notifications/mail, or call live services. Credentials are supplied later through a gitignored `.env`; keep `.env.example` safe to commit.

All wire fields and Tauri command argument names use snake_case. Times are Unix milliseconds. Rust owns persisted state. Frontend reads `get_snapshot` and refreshes on `oris:changed` events (event payload may be empty).

## Commands

- `get_snapshot {}` -> Snapshot below
- `get_permissions {}` -> `{camera,accessibility,input_monitoring,full_disk_access,full_disk_detail}`; read-only live permission checks
- `update_settings {patch: Partial<Settings>}` -> Settings; deep merge nested settings
- `save_secret {name,value}` -> void. Names: minimax, summary, mail:<source_id>. Empty value deletes the Keychain override; env credentials remain available.
- `create_source {name,kind}` -> `{source,token}`; kind webhook/mail/notification; token only for webhook
- `save_source {source}` -> Source; preserves server-owned token fields
- `rotate_source_token {id}` -> `{token}`
- `delete_source {id}` -> void
- `submit_speech {text}` -> Job; local UI direct text
- `job_action {id,action,confirm_private}` -> void; actions play/pause/skip/retry/replay/handled/unhandled/cancel; play requires explicit confirmation for private items; HTTP has no equivalent bypass
- `player_action {action}` -> void; pause/resume/stop/skip
- `presence_action {action}` -> JSON; enroll/verify/forget/request_camera/open_camera_settings/open_accessibility_settings/open_full_disk_settings
- `test_connection {kind,source_id}` -> string; kind minimax/summary/mail; source_id nullable
- `save_automation {rule}` -> AutomationRule
- `delete_automation {id}` -> void
- `clear_history {}` -> void
- `get_output_devices {}` -> `[{id,name,is_default}]`

## Snapshot

```
{
 settings: Settings,
 secret_status: {minimax:boolean,summary:boolean},
 presence: {state:'unknown'|'present'|'away'|'locked',identity_valid:boolean,identity_expires_at:number|null,last_verified_at:number|null,reason:string,locked:boolean,idle_seconds:number,camera_permission:string,camera_busy:boolean,accessibility:boolean,enrolled:boolean},
 sources: Source[], jobs: Job[], events: EventRecord[],
 automations: AutomationRule[], automation_runs: AutomationRun[],
 playback: {job_id:string|null,status:string,elapsed_ms:number,duration_ms:number|null},
 diagnostics: {api_running:boolean,api_error:string|null,notification_access:object,mail:Record<string,string>,env_loaded:boolean,env_path:string|null}
}
```

Settings: `{speech:{base_url,model,voice_id,speed,pitch,volume},summary:{base_url,model},server:{enabled,host,port},notifications_enabled,presence_enabled,paused,quiet,quiet_schedule_enabled,quiet_start,quiet_end,pause_during_meetings,retention_days,merge_window_seconds,idle_seconds,identity_ttl_seconds,away_poll_seconds,output_device,onboarding_completed,autostart}`. All names strings unless clearly numeric/boolean. Defaults 1.2/-1, 7 days,5/120/300/60 seconds,output_device="default". Secrets never included.

Source: `{id,name,kind,enabled,sensitivity:'normal'|'private',summary_enabled,token_hint:string|null,config:object,created_at:number}`. Mail config `{id,host,port,username,mailbox,secret_env}`; password via save_secret or secret_env only. Notification config `{bundle_id}`. Webhook token scoped to Source; request cannot lower source sensitivity.

EventRecord: `{id,source_id,source,title,body,conversation_id,priority:'normal'|'urgent',sensitivity,created_at:number,handled:boolean}`.

Job: `{id,source_id,source_name,kind:'event'|'speak',title,text,original_text,event_ids:string[],status,wait_reason:string|null,error:string|null,priority,sensitivity,created_at:number,updated_at:number,ready_at:number,expires_at:number|null,handled:boolean}`. Status pending_summary/queued/synthesizing/playing/paused/completed/skipped/expired/failed/interrupted/cancelled.

AutomationRule: `{id,name,trigger,source_id:string|null,enabled,executable,args:string[],timeout_seconds:number}`. Triggers message.received/summary.ready/speech.completed/presence.returned. AutomationRun: `{id,rule_id,rule_name,event,started_at:number,finished_at:number|null,success:boolean,output,error:string|null}`.

## Scope and behavior

Source events merge for 5 seconds; speech text is never summarized. Sensitive audio requires new verification immediately before sound, normal uses valid5min cache. Camera failure keeps automatic jobs queued; a local explicit play can allow ONLY that current job while unlocked, confirmation for private. Locks/absence/stranger/multiple revoke identity and stop sound. Restarted playback becomes interrupted, no automatic replay. IMAP first connect cursor baseline new-only; BODY.PEEK, no Seen mutation or attachments.

The current source layout is documented in `docs/ARCHITECTURE.md`. Rust modules
are grouped under `app`, `domain`, `storage`, `integrations`, and `platform`.
Moving these modules does not change the Tauri command names or HTTP routes.
