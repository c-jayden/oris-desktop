//! Narrow per-user Task Scheduler adapter. No passwords or global enumeration.
use super::windows_task::Definition;
use windows::{
    core::{Interface, BSTR},
    Win32::{
        Foundation::{RPC_E_CHANGED_MODE, VARIANT_BOOL},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            TaskScheduler::*,
            Variant::VARIANT,
        },
    },
};
struct Apartment(bool);
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
struct Scheduler {
    folder: ITaskFolder,
    _service: ITaskService,
    _apartment: Apartment,
}
fn native<T>(value: windows::core::Result<T>) -> Result<T, String> {
    value.map_err(|_| "Windows task operation failed; ownership/state is unconfirmed".into())
}
fn text(value: BSTR) -> Result<String, String> {
    if value.len() > 32768 {
        return Err("Task metadata exceeds its bound".into());
    }
    String::from_utf16(&value).map_err(|_| "Invalid task metadata".into())
}
impl Scheduler {
    fn connect() -> Result<Self, String> {
        unsafe {
            let status = CoInitializeEx(None, COINIT_MULTITHREADED);
            let apartment = if status.is_ok() {
                Apartment(true)
            } else if status == RPC_E_CHANGED_MODE {
                Apartment(false)
            } else {
                return Err("Task Scheduler apartment unavailable".into());
            };
            let service: ITaskService =
                native(CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER))?;
            native(service.Connect(
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
            ))?;
            let folder = native(service.GetFolder(&BSTR::from("\\")))?;
            Ok(Self {
                _apartment: apartment,
                _service: service,
                folder,
            })
        }
    }
    fn get(&self, expected: &Definition) -> Result<Option<IRegisteredTask>, String> {
        unsafe {
            match self.folder.GetTask(&BSTR::from(expected.name.as_str())) {
                Ok(task) => {
                    verify(&task, expected)?;
                    Ok(Some(task))
                }
                Err(error) if error.code().0 == 0x80070002u32 as i32 => Ok(None),
                Err(_) => Err("Task lookup failed; absence is not confirmed".into()),
            }
        }
    }
}
unsafe fn verify(task: &IRegisteredTask, expected: &Definition) -> Result<ITaskDefinition, String> {
    if text(native(task.Path())?)? != format!("\\{}", expected.name) {
        return Err("Registered task path differs from installation UUID".into());
    }
    let definition = native(task.Definition())?;
    let mut data = BSTR::new();
    native(definition.Data(&mut data))?;
    if text(data)? != expected.marker {
        return Err("Task installation/dataset marker changed".into());
    }
    let principal = native(definition.Principal())?;
    let mut user = BSTR::new();
    let mut group = BSTR::new();
    let mut logon = TASK_LOGON_TYPE::default();
    let mut level = TASK_RUNLEVEL_TYPE::default();
    native(principal.UserId(&mut user))?;
    native(principal.GroupId(&mut group))?;
    native(principal.LogonType(&mut logon))?;
    native(principal.RunLevel(&mut level))?;
    if text(user)? != expected.user_sid
        || !text(group)?.is_empty()
        || logon != TASK_LOGON_INTERACTIVE_TOKEN
        || level != TASK_RUNLEVEL_LUA
    {
        return Err("Task principal differs from the interactive user".into());
    }
    let actions = native(definition.Actions())?;
    let mut count = 0;
    native(actions.Count(&mut count))?;
    if count != 1 {
        return Err("Task actions changed".into());
    }
    let action = native(actions.get_Item(1))?;
    let mut kind = TASK_ACTION_TYPE::default();
    native(action.Type(&mut kind))?;
    if kind != TASK_ACTION_EXEC {
        return Err("Task is not a direct executable action".into());
    }
    let action: IExecAction = native(action.cast())?;
    let (mut path, mut arguments, mut directory) = (BSTR::new(), BSTR::new(), BSTR::new());
    native(action.Path(&mut path))?;
    native(action.Arguments(&mut arguments))?;
    native(action.WorkingDirectory(&mut directory))?;
    if text(path)? != expected.executable
        || text(arguments)? != expected.arguments
        || text(directory)? != expected.working_directory
    {
        return Err("Task executable/arguments/data path changed; not run or modified".into());
    }
    let triggers = native(definition.Triggers())?;
    native(triggers.Count(&mut count))?;
    if count != 1 {
        return Err("Task triggers changed".into());
    }
    let trigger = native(triggers.get_Item(1))?;
    let mut trigger_type = TASK_TRIGGER_TYPE2::default();
    native(trigger.Type(&mut trigger_type))?;
    if trigger_type != TASK_TRIGGER_LOGON {
        return Err("Task must have only its user logon trigger".into());
    }
    let trigger: ILogonTrigger = native(trigger.cast())?;
    let mut trigger_user = BSTR::new();
    native(trigger.UserId(&mut trigger_user))?;
    if text(trigger_user)? != expected.user_sid {
        return Err("Task logon user changed".into());
    }
    let settings = native(definition.Settings())?;
    let mut instances = TASK_INSTANCES_POLICY::default();
    let mut restarts = 0;
    let (mut interval, mut limit) = (BSTR::new(), BSTR::new());
    native(settings.MultipleInstances(&mut instances))?;
    native(settings.RestartCount(&mut restarts))?;
    native(settings.RestartInterval(&mut interval))?;
    native(settings.ExecutionTimeLimit(&mut limit))?;
    if instances != TASK_INSTANCES_IGNORE_NEW
        || restarts != 3
        || text(interval)? != "PT1M"
        || text(limit)? != "PT0S"
    {
        return Err("Task supervision policy changed".into());
    }
    macro_rules! disabled {
        ($method:ident) => {
            let mut value = VARIANT_BOOL::default();
            native(settings.$method(&mut value))?;
            if value.as_bool() {
                return Err("Task acquired an unexpected execution condition".into());
            }
        };
    }
    disabled!(DisallowStartIfOnBatteries);
    disabled!(StopIfGoingOnBatteries);
    disabled!(StartWhenAvailable);
    disabled!(RunOnlyIfNetworkAvailable);
    disabled!(RunOnlyIfIdle);
    disabled!(WakeToRun);
    disabled!(Hidden);
    Ok(definition)
}
fn security(expected: &Definition) -> VARIANT {
    VARIANT::from(
        format!(
            "O:{}D:P(A;;FA;;;{})(A;;FA;;;SY)",
            expected.user_sid, expected.user_sid
        )
        .as_str(),
    )
}
pub fn prepare(expected: &Definition, login: bool) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    if scheduler.get(expected)?.is_some() {
        return Ok(());
    }
    unsafe {
        // CREATE never adopts or updates an unknown task on a name collision.
        let task = native(scheduler.folder.RegisterTask(
            &BSTR::from(expected.name.as_str()),
            &BSTR::from(expected.xml(login)),
            TASK_CREATE.0,
            &VARIANT::from(expected.user_sid.as_str()),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &security(expected),
        ))?;
        verify(&task, expected)?;
        Ok(())
    }
}
pub fn start(expected: &Definition) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    let task = scheduler
        .get(expected)?
        .ok_or("Bound task is not registered")?;
    unsafe {
        if native(task.State())? == TASK_STATE_RUNNING {
            return Ok(());
        }
        if !native(task.Enabled())?.as_bool() {
            return Err(
                "Bound task is disabled during installation; reconcile before starting".into(),
            );
        }
        native(task.Run(&VARIANT::default()))?;
        Ok(())
    }
}
pub fn set_login(expected: &Definition, enabled: bool) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    let task = scheduler.get(expected)?.ok_or("Bound task missing")?;
    unsafe {
        let definition = verify(&task, expected)?;
        let trigger = native(native(definition.Triggers())?.get_Item(1))?;
        native(trigger.SetEnabled(VARIANT_BOOL::from(enabled)))?;
        let task = native(scheduler.folder.RegisterTaskDefinition(
            &BSTR::from(expected.name.as_str()),
            &definition,
            TASK_UPDATE.0,
            &VARIANT::from(expected.user_sid.as_str()),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &security(expected),
        ))?;
        verify(&task, expected)?;
        Ok(())
    }
}
pub fn quiesce(expected: &Definition) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    if let Some(task) = scheduler.get(expected)? {
        unsafe {
            native(task.SetEnabled(VARIANT_BOOL::from(false)))?;
        }
    }
    Ok(())
}
pub fn enable(expected: &Definition) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    let task = scheduler.get(expected)?.ok_or("Bound task missing")?;
    unsafe {
        native(task.SetEnabled(VARIANT_BOOL::from(true)))?;
    }
    Ok(())
}
pub fn remove_stopped(expected: &Definition) -> Result<(), String> {
    let scheduler = Scheduler::connect()?;
    if let Some(task) = scheduler.get(expected)? {
        unsafe {
            let state = native(task.State())?;
            if !matches!(state, TASK_STATE_READY | TASK_STATE_DISABLED) {
                return Err("Bound task has not stopped; registration retained".into());
            }
            native(
                scheduler
                    .folder
                    .DeleteTask(&BSTR::from(expected.name.as_str()), 0),
            )?;
        }
    }
    Ok(())
}
pub fn status(expected: &Definition) -> Result<serde_json::Value, String> {
    let scheduler = Scheduler::connect()?;
    let Some(task) = scheduler.get(expected)? else {
        return Ok(serde_json::json!({"registered":false}));
    };
    unsafe {
        Ok(
            serde_json::json!({"registered":true,"enabled":native(task.Enabled())?.as_bool(),"state":native(task.State())?.0,"last_result":native(task.LastTaskResult())?}),
        )
    }
}
