use super::*;

pub(super) fn tail_id(store: &GroupStore, group_id: &str) -> io::Result<String> {
    store.load(group_id)?;
    Ok(ledger::tail(&store.ledger_path(group_id)?, 1)?
        .last()
        .map(|e| e.id.clone())
        .unwrap_or_default())
}

pub fn save_preferences(home: &HomeLayout, next: VoicePreferences) -> io::Result<VoicePreferences> {
    let store = GroupStore::new(home.clone())?;
    update(home, |state| {
        if state.preferences.revision != next.revision {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Voice preferences changed on another page; reload before saving",
            ));
        }
        install_preferences(&store, state, next)
    })
}

/// An attached Voice target may enable its source without overwriting any
/// other preference or a more inclusive selection. Return its new revision.
pub fn enable_target(
    home: &HomeLayout,
    target: &VoiceTarget,
    deadline: Option<std::time::Instant>,
) -> io::Result<Option<u64>> {
    let store = GroupStore::new(home.clone())?;
    update_if_changed(home, |state| {
        if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Voice target confirmation expired",
            ));
        }
        let mut next = state.preferences.clone();
        match target {
            VoiceTarget::Chet {} => next.chet_enabled = true,
            VoiceTarget::Member { group_id, .. } => {
                let scope = next.groups.entry(group_id.clone()).or_default();
                if *scope == NotificationScope::Off {
                    *scope = NotificationScope::ToUser;
                }
            }
        }
        if next == state.preferences {
            return Ok((None, false));
        }
        let next = install_preferences(&store, state, next)?;
        Ok((Some(next.revision), true))
    })
}

fn install_preferences(
    store: &GroupStore,
    state: &mut State,
    mut next: VoicePreferences,
) -> io::Result<VoicePreferences> {
    if next.groups.len() > 256 {
        return Err(invalid(
            "at most 256 Voice Group subscriptions are supported",
        ));
    }
    next.groups
        .retain(|_, scope| *scope != NotificationScope::Off);
    for (group_id, scope) in &next.groups {
        let before = state
            .preferences
            .groups
            .get(group_id)
            .copied()
            .unwrap_or_default();
        let enable_to_user = before == NotificationScope::Off;
        let enable_other =
            *scope == NotificationScope::AllChat && before != NotificationScope::AllChat;
        if !enable_to_user && !enable_other {
            continue;
        }
        let boundary = tail_id(store, group_id)?;
        let progress = state
            .groups
            .entry(group_id.clone())
            .or_insert_with(|| GroupProgress {
                cursor: boundary.clone(),
                ..Default::default()
            });
        let barrier = (progress.cursor != boundary && !boundary.is_empty()).then_some(boundary);
        if enable_to_user {
            progress.to_user_boundary = barrier.clone();
        }
        if enable_other {
            progress.other_boundary = barrier;
        }
    }
    if next.chet_enabled != state.preferences.chet_enabled {
        state.chet_cursor = if next.chet_enabled {
            Some(chet_head(store.home())?)
        } else {
            None
        };
    }
    for result in state.results.values_mut() {
        if result.output_submitted || result.output_suppressed {
            continue;
        }
        result.output_policy_revoked |= match &result.direct_source {
            Some(VoiceDirectSource::Chet { .. }) => !next.chet_enabled,
            Some(VoiceDirectSource::Group { .. }) => result
                .sources
                .first()
                .and_then(|source| state.notifications.get(&source.key()))
                .is_some_and(|item| !scope_allows(&next, item)),
            None => false,
        };
    }
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| invalid("Voice preference revision overflow"))?;
    state.preferences = next.clone();
    Ok(next)
}

pub(super) fn chet_head(home: &HomeLayout) -> io::Result<u64> {
    chet_history::Store::new(home.root())
        .page(None, 1)
        .map(|page| page.head)
        .map_err(io::Error::other)
}

pub fn origin_for_launch(
    home: &HomeLayout,
    runtime: cccc_contracts::ActorRuntime,
    thread_id: Option<&str>,
) -> io::Result<String> {
    let state = read(home)?;
    Ok(thread_id
        .and_then(|thread_id| {
            state
                .origins
                .iter()
                .find(|(_, origin)| origin.runtime == runtime && origin.thread_id == thread_id)
                .map(|(token, _)| token.clone())
        })
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()))
}

pub fn register_origin(
    home: &HomeLayout,
    token: &str,
    generation: &str,
    thread_id: &str,
    runtime: cccc_contracts::ActorRuntime,
) -> io::Result<()> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("invalid managed Voice origin"));
    }
    update(home, |state| {
        // Origins are only live ingress bindings. Durable requests hold their own exact copy.
        state.origins.clear();
        state.origins.insert(
            token.into(),
            Origin {
                generation: generation.into(),
                thread_id: thread_id.into(),
                runtime,
            },
        );
        Ok(())
    })
}

/// Check a host-provided origin before a message has any side effects.
pub fn require_active_origin(home: &HomeLayout, token: &str) -> io::Result<()> {
    if read(home)?.origins.contains_key(token) {
        Ok(())
    } else {
        Err(invalid("Voice Analyst origin is no longer active"))
    }
}

/// The Runtime launch that an active origin was given to.
pub fn origin_generation(home: &HomeLayout, token: &str) -> io::Result<String> {
    read(home)?
        .origins
        .remove(token)
        .map(|origin| origin.generation)
        .ok_or_else(|| invalid("Voice Analyst origin is no longer active"))
}

/// Called BEFORE canonical ledger append. A failed append leaves only an inert intent.
/// This function never copies the host-only token into the ledger event.
pub fn register_request(home: &HomeLayout, token: &str, event: &Event) -> io::Result<()> {
    let source_user = event
        .data
        .get("src_group_id")
        .and_then(|v| v.as_str())
        .is_some_and(|group| event.by == format!("{group}::user"));
    let store = GroupStore::new(home.clone())?;
    let group = store.load(&event.group_id)?;
    if event.kind != "chat.message"
        || !(event.by == "user"
            || source_user
            || crate::actors::has_current_chet_provenance(&group, event))
    {
        return Err(invalid(
            "Voice request origin requires a user- or Chet-authored formal message",
        ));
    }
    let actor_ids = group
        .actors
        .iter()
        .filter(|actor| crate::inbox::is_for_actor(&group, event, &actor.id))
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    update(home, |state| {
        let origin = state
            .origins
            .get(token)
            .cloned()
            .ok_or_else(|| invalid("Voice Analyst origin is no longer active"))?;
        if actor_ids.is_empty() {
            return Ok(());
        }
        let source = VoiceMessageRef {
            group_id: event.group_id.clone(),
            event_id: event.id.clone(),
        };
        state
            .groups
            .entry(event.group_id.clone())
            .or_insert(GroupProgress {
                cursor: tail_id(&store, &event.group_id)?,
                ..Default::default()
            });
        state.requests.insert(
            source.key(),
            RequestSource {
                source,
                actor_ids,
                origin,
            },
        );
        Ok(())
    })
}

pub(super) fn recipients(event: &Event) -> Vec<String> {
    event
        .data
        .get("to")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim_start_matches('@').to_owned())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn eligible(
    preferences: &VoicePreferences,
    viewed: &BTreeSet<VoiceMessageRef>,
    item: &VoiceNotification,
) -> bool {
    if item.kind == VoiceMessageKind::RequestReply {
        return true;
    }
    scope_allows(preferences, item)
        && !(preferences.suppress_viewed && viewed.contains(&item.source))
}

pub(super) fn scope_allows(preferences: &VoicePreferences, item: &VoiceNotification) -> bool {
    let scope = preferences
        .groups
        .get(&item.source.group_id)
        .copied()
        .unwrap_or_default();
    scope == NotificationScope::AllChat || (scope == NotificationScope::ToUser && item.to_user)
}

pub fn mark_viewed(home: &HomeLayout, messages: &[VoiceMessageRef]) -> io::Result<()> {
    if messages.len() > 128 {
        return Err(invalid("at most 128 viewed messages per batch"));
    }
    let store = GroupStore::new(home.clone())?;
    update(home, |state| {
        for source in messages {
            let event =
                ledger::find_event(&store.ledger_path(&source.group_id)?, &source.event_id)?
                    .filter(|event| event.kind == "chat.message")
                    .ok_or_else(|| invalid("viewed source is not an existing chat message"))?;
            if event.by == "user" {
                continue;
            }
            let Some(progress) = state.groups.get(&source.group_id) else {
                continue;
            };
            let pending = state.notifications.contains_key(&source.key());
            let unscanned = ledger::inspect(
                &store.ledger_path(&source.group_id)?,
                |_, positions| match (
                    positions.get(&source.event_id),
                    positions.get(&progress.cursor),
                ) {
                    (Some(event), Some(cursor)) => event > cursor,
                    (Some(_), None) => progress.cursor.is_empty(),
                    _ => false,
                },
            )?;
            if pending || unscanned {
                state.viewed.insert(source.clone());
            }
        }
        Ok(())
    })
}

/// Record visibility of exact Chet history results, including the different
/// result IDs Chet may write for inputs that share one Runtime turn.
pub fn mark_chet_viewed(home: &HomeLayout, ids: &[Uuid]) -> io::Result<()> {
    if ids.len() > RECENT_RESULTS || ids.iter().any(Uuid::is_nil) {
        return Err(invalid("invalid Chet viewed result batch"));
    }
    if ids.is_empty() {
        return Ok(());
    }
    let history = chet_history::Store::new(home.root());
    update_if_changed(home, |state| {
        let Some(cursor) = state.chet_cursor else {
            return Ok(((), false));
        };
        let mut unseen_ids = ids.iter().copied().collect::<BTreeSet<_>>();
        let mut before = None;
        let mut changed = false;
        loop {
            let page = history
                .page(before, CHET_PAGE_SIZE)
                .map_err(io::Error::other)?;
            for record in &page.records {
                let id = match record {
                    chet_history::Record::Result { id, .. }
                    | chet_history::Record::NotStarted { id, .. } => id,
                    _ => continue,
                };
                if !unseen_ids.remove(id) {
                    continue;
                }
                let Some(report) = chet_history_report(record) else {
                    continue;
                };
                let worth_retaining = match state.results.get(&report.key) {
                    Some(result) => !result.output_submitted && !result.output_suppressed,
                    None => page.head > cursor,
                };
                if worth_retaining && !state.chet_viewed.contains_key(&report.key) {
                    state.chet_viewed.insert(report.key, page.head);
                    changed = true;
                }
            }
            if unseen_ids.is_empty() {
                return Ok(((), changed));
            }
            let Some(previous) = page.before else {
                return Err(invalid(
                    "viewed source is not an existing Chet history result",
                ));
            };
            before = Some(previous);
        }
    })
}
