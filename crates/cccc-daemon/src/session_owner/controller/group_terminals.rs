//! Group terminal registration, attachment, reading, and mutations.

use super::*;

pub(super) fn group_terminal_registration(
    controller: &Controller,
    group: &str,
) -> io::Result<Option<GroupTerminalRegistration>> {
    Ok(controller
        .group_terminals
        .lock()
        .map_err(poisoned)?
        .get(group)
        .cloned())
}

pub(super) fn remove_group_terminal(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<()> {
    let mut terminals = controller.group_terminals.lock().map_err(poisoned)?;
    if terminals.get(&held.target.group_id).is_some_and(|current| {
        current.target == held.target && Arc::ptr_eq(&current.client, &held.client)
    }) {
        terminals.remove(&held.target.group_id);
        controller.changed();
    }
    Ok(())
}

pub(super) fn group_terminal_error(code: &str, message: &str) -> io::Error {
    io::Error::other(Failure::new(code, message))
}

pub(super) fn group_terminal_status(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<Option<cccc_contracts::group_terminal::GroupTerminalStatus>> {
    match held
        .client
        .group_terminal_read(held.target.clone(), GroupTerminalRead::Status)
    {
        Ok(value) => serde_json::from_value(value)
            .map(Some)
            .map_err(io::Error::other),
        Err(error)
            if crate::session_owner::runtime::failure_code(&error)
                == Some("group_terminal_closed") =>
        {
            if let Some(start) = held.start.as_ref() {
                match held.client.query(start)? {
                    OperationState::Pending | OperationState::Unknown => {
                        return Err(group_terminal_error(
                            "group_terminal_start_pending",
                            "The original Group terminal start remains unconfirmed.",
                        ));
                    }
                    OperationState::Finished { .. } | OperationState::NotAdmitted => {}
                }
            } else {
                remove_group_terminal(controller, held)?;
            }
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn read_group_terminal(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    read: GroupTerminalRead,
) -> io::Result<Option<serde_json::Value>> {
    let controller = for_home(home)?;
    let Some(held) = group_terminal_registration(&controller, group)? else {
        return Ok(None);
    };
    check_group_terminal_generation(&held, generation)?;
    if matches!(read, GroupTerminalRead::Status) {
        return group_terminal_status(&controller, &held)
            .map(|value| value.map(|status| serde_json::json!(status)));
    }
    held.client.group_terminal_read(held.target, read).map(Some)
}

pub(super) fn check_group_terminal_generation(
    held: &GroupTerminalRegistration,
    generation: Option<&str>,
) -> io::Result<()> {
    if generation.is_some_and(|expected| expected != held.target.generation) {
        return Err(group_terminal_error(
            "group_terminal_changed",
            "The Group terminal was reopened.",
        ));
    }
    Ok(())
}

pub(in crate::session_owner) fn group_terminal_attachment(
    home: &HomeLayout,
    group: &str,
    generation: &str,
) -> io::Result<(Arc<Client>, GroupTerminalRef)> {
    let controller = for_home(home)?;
    let held = group_terminal_registration(&controller, group)?.ok_or_else(|| {
        group_terminal_error("group_terminal_closed", "The Group terminal is closed.")
    })?;
    check_group_terminal_generation(&held, Some(generation))?;
    Ok((held.client, held.target))
}

pub(crate) fn group_terminal_groups(home: &HomeLayout) -> io::Result<Vec<String>> {
    let controller = for_home(home)?;
    let terminals = controller.group_terminals.lock().map_err(poisoned)?;
    Ok(terminals.keys().cloned().collect())
}

pub(crate) fn start_group_terminal(
    home: &HomeLayout,
    target: GroupTerminalRef,
    launch: cccc_runtime::group_terminal::GroupTerminalLaunch,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let construction = controller.construction.lock().map_err(poisoned)?;
    if let Some(previous) = group_terminal_registration(&controller, &target.group_id)? {
        let status = group_terminal_status(&controller, &previous)?;
        acknowledge_group_terminal_start(&controller, &previous)?;
        if let Some(status) = status {
            if status.running {
                return Ok(serde_json::json!(status));
            }
            change_group_terminal(&controller, &previous, GroupTerminalAction::Stop)?;
        } else {
            remove_group_terminal(&controller, &previous)?;
        }
    }
    let (client, _) = current_factory(&controller)?;
    let mut pending = None;
    let admission = client.mutate_tracked(
        Mutation::GroupTerminal {
            target: target.clone(),
            action: GroupTerminalAction::Start { launch },
        },
        |operation| {
            let held = GroupTerminalRegistration {
                client: client.clone(),
                target: target.clone(),
                start: Some(operation.clone()),
            };
            controller
                .group_terminals
                .lock()
                .map_err(poisoned)?
                .insert(target.group_id.clone(), held.clone());
            pending = Some(held);
            controller.changed();
            Ok(())
        },
    );
    if let Err(error) = &admission
        && crate::session_owner::runtime::failure_code(error).is_some()
        && let Some(held) = pending.as_ref()
    {
        remove_group_terminal(&controller, held)?;
    }
    let operation = admission?;
    drop(construction);
    let result = client.wait(&operation, Duration::from_secs(60))?;
    if let Some(held) = controller
        .group_terminals
        .lock()
        .map_err(poisoned)?
        .get_mut(&target.group_id)
        .filter(|held| held.start.as_ref() == Some(&operation))
    {
        held.start = None;
    }
    let _ = client.acknowledge(&operation);
    retire_unused_factories(&controller);
    Ok(result)
}

pub(super) fn acknowledge_group_terminal_start(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<()> {
    if let Some(operation) = held.start.as_ref()
        && matches!(
            held.client.query(operation)?,
            OperationState::Finished { .. }
        )
    {
        held.client.acknowledge(operation)?;
        if let Some(current) = controller
            .group_terminals
            .lock()
            .map_err(poisoned)?
            .get_mut(&held.target.group_id)
            .filter(|current| current.start.as_ref() == Some(operation))
        {
            current.start = None;
        }
    }
    Ok(())
}

pub(crate) fn perform_group_terminal(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    action: GroupTerminalAction,
) -> io::Result<Option<serde_json::Value>> {
    let controller = for_home(home)?;
    let Some(held) = group_terminal_registration(&controller, group)? else {
        return Ok(None);
    };
    check_group_terminal_generation(&held, generation)?;
    change_group_terminal(&controller, &held, action).map(Some)
}

pub(super) fn change_group_terminal(
    controller: &Controller,
    held: &GroupTerminalRegistration,
    action: GroupTerminalAction,
) -> io::Result<serde_json::Value> {
    let stopping = matches!(action, GroupTerminalAction::Stop);
    let operation = held.client.mutate(Mutation::GroupTerminal {
        target: held.target.clone(),
        action,
    })?;
    let result = held.client.wait(&operation, Duration::from_secs(60));
    if result
        .as_ref()
        .err()
        .is_none_or(|error| crate::session_owner::runtime::failure_code(error).is_some())
    {
        let _ = held.client.acknowledge(&operation);
    }
    if stopping && result.is_ok() {
        acknowledge_group_terminal_start(controller, held)?;
        remove_group_terminal(controller, held)?;
        retire_unused_factory(controller, &held.client);
    }
    result
}
