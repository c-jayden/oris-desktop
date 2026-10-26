// Execute persisted script intents with bounded concurrency and record each outcome.
use crate::{app::core::Core, integrations::automation};
use std::{sync::Arc, time::Duration};

pub async fn run(core: Arc<Core>) {
    let mut children = tokio::task::JoinSet::new();
    loop {
        if core.is_stopping() {
            return;
        }
        while children.try_join_next().is_some() {}
        let Ok(permit) = core.script_slots.clone().acquire_owned().await else {
            return;
        };
        match core.db.claim_script().await {
            Ok(Some(mut intent)) => {
                let core = core.clone();
                core.tasks.clone().spawn_in(&mut children,async move {
                    if core.db.operation_cancel_requested(&intent.run.id).await.unwrap_or(false){
                        if core.db.stop_script_unknown(intent.run).await.is_err(){log::error!("AUTOMATION_CANCELLATION_UNRECORDED; detail=redacted");}core.changed();drop(permit);return;
                    }
                    let result={
                        let script=automation::run_script(&intent.rule,intent.payload);tokio::pin!(script);
                        tokio::select!{biased;_=core.db.wait_operation_cancel(&intent.run.id)=>None,result=&mut script=>Some(result)}
                    };
                    let Some(result)=result else {
                        if core.db.stop_script_unknown(intent.run).await.is_err(){log::error!("AUTOMATION_CANCELLATION_UNRECORDED; detail=redacted");}core.changed();drop(permit);return;
                    };
                    match result {
                        Ok(result)=>{intent.run.success=result.success;intent.run.output=format!("{}{}",result.stdout,result.stderr);if !result.success{intent.run.error=Some(format!("Script exit code: {:?}",result.exit_code));}},
                        Err(error)=>intent.run.error=Some(error),
                    }
                    if core.db.finish_script(intent.run).await.is_err(){log::error!("AUTOMATION_OUTCOME_UNRECORDED; detail=redacted");}
                    core.changed();drop(permit);
                });
            }
            Ok(None) => {
                drop(permit);
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(_) => {
                drop(permit);
                log::warn!("AUTOMATION_CLAIM_FAILED; detail=redacted");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
