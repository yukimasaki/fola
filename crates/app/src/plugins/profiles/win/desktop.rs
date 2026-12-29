// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Cross-profile routing. Window properties die with their HWND. The shell
//! decides membership at request time, even after a window has been moved.
use super::{Catalog, catalog, live_pid, paths, routing_flag, running};
pub(crate) use crate::platform::profile_desktop::{mark, stamp};
#[cfg(test)]
use crate::shell::WindowRef;
use crate::{
    instance::{self, OpenRequest, Page, Request},
    platform::profile_desktop::{self as pipe, Candidate},
};
#[derive(Default, Debug, PartialEq)]
pub(super) enum Destination<'a> {
    #[default]
    Empty,
    Elsewhere,
    Here(&'a str, u32),
}
fn choose<'a>(
    windows: &[Candidate],
    membership: &[bool],
    profiles: &[(u32, &'a str)],
) -> Destination<'a> {
    let mut best = None;
    let mut result = Destination::Empty;
    for (i, w) in windows.iter().enumerate() {
        let Some(&(_, id)) = profiles
            .iter()
            .find(|&&(pid, id)| pid == w.pid && id != "guest" && !id.is_empty())
        else {
            continue;
        };
        if matches!(result, Destination::Empty) {
            result = Destination::Elsewhere
        }
        if membership.get(i) == Some(&true) && best.is_none_or(|at| w.at > at) {
            best = Some(w.at);
            result = Destination::Here(id, w.pid);
        }
    }
    result
}
pub(super) fn destination(c: &Catalog) -> Destination<'_> {
    if paths::is_portable() || c.items.len() < 2 {
        return Destination::Empty;
    }
    let mut candidates = pipe::candidates();
    if candidates.is_empty() {
        return Destination::Empty;
    }
    let Ok(exe) = std::env::current_exe() else {
        return Destination::Elsewhere;
    };
    let profiles = c
        .items
        .iter()
        .filter_map(|profile| {
            let id = profile.id.as_str();
            if id == "guest"
                || !(id == "main" || (id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())))
            {
                return None;
            }
            let pid = live_pid(id)?;
            if !candidates.iter().any(|w| w.pid == pid) || routing_flag(pid).exists() {
                return None;
            }
            instance::same_file(&exe, &pipe::process_exe(pid)?).then_some((pid, id))
        })
        .collect::<Vec<_>>();
    candidates.retain(|w| profiles.iter().any(|&(pid, _)| pid == w.pid));
    let refs = candidates.iter().map(|w| w.window).collect::<Vec<_>>();
    let here = crate::platform::sys::on_current_desktop(&refs);
    choose(&candidates, &here, &profiles)
}

pub(super) fn launch(args: &[String]) -> bool {
    args.iter().skip(1).all(|s| {
        !s.starts_with('-')
            || matches!(
                s.as_str(),
                "--home"
                    | "--"
                    | instance::TASKBAR_WINDOW_ARG
                    | instance::NEW_WINDOW_ARG
                    | crate::platform::sys::RELAUNCHED_ARG
            )
    })
}

/// Only external shell entry points call this. Receiving an IPC message never
/// forwards it again. Explicit profile launches retain their original target.
pub(crate) fn forward_external(request: &Request) -> bool {
    #[cfg(test)]
    if super::TEST_PROFILE_ROOT.read().is_none() {
        return false;
    }
    if paths::is_portable()
        || paths::profile_id() == "guest"
        || routing_flag(std::process::id()).exists()
    {
        return false;
    }
    let Ok(c) = catalog() else { return false };
    if c.items.len() < 2 || running("guest") {
        return false;
    }
    let Destination::Here(id, pid) = destination(&c) else {
        return false;
    };
    if pid == std::process::id()
        || id == paths::profile_id()
        || !c.items.iter().any(|p| p.id == id && p.auth == 0)
    {
        return false;
    }
    let dir = if id == "main" {
        super::root().clone()
    } else {
        super::root().join("Profiles").join(id)
    };
    if dir
        .join("settings.json.locked")
        .try_exists()
        .unwrap_or(true)
    {
        return false;
    }
    pipe::forward_to_profile(id, pid, request)
}
pub(crate) fn fresh_request() -> Request {
    Request::Open(OpenRequest {
        path: None,
        bench: None,
        bench_out: None,
        launched_unix_ms: crate::open_request::unix_ms_now(),
        page: None,
        new_window: false,
        force_tab: false,
        from_handler: false,
    })
}
pub(crate) fn shell_request(target: &arke_core::takeover::Target, select: &[String]) -> Request {
    use arke_core::takeover::Target;
    let Request::Open(mut open) = fresh_request() else {
        unreachable!()
    };
    match target {
        Target::Folder(path) if !select.is_empty() => {
            return Request::Select {
                folder: path.clone(),
                items: select.iter().map(|s| path.join(s)).collect(),
            };
        }
        Target::Folder(path) => open.path = Some(path.clone()),
        Target::Home => open.page = Some(Page::Home),
        Target::RecycleBin => open.page = Some(Page::RecycleBin),
    }
    Request::Open(open)
}
#[cfg(test)]
mod tests {
    use super::*;
    use Destination::*;
    #[test]
    fn last_active_is_scoped_to_current_desktop() {
        let w = |pid, at| Candidate {
            window: WindowRef::from_raw(pid as isize),
            pid,
            at,
        };
        let a = [w(1, 100), w(2, 90), w(1, 60), w(3, 200), w(4, 300)];
        let profiles = [(1, "main"), (2, "works"), (3, "guest")];
        assert_eq!(
            choose(&a, &[false, true, true, true, true], &profiles),
            Here("works", 2)
        );
        assert_eq!(
            choose(&a, &[true, false, false, true, true], &profiles),
            Here("main", 1)
        );
        assert_eq!(choose(&a, &[false; 5], &profiles), Elsewhere);
        assert_eq!(choose(&a, &[], &profiles), Elsewhere);
        assert_eq!(choose(&a, &[true; 5], &profiles), Here("main", 1));
        assert_eq!(choose(&[], &[], &profiles), Empty);
        assert_eq!(choose(&a, &[true; 5], &[(2, "works")]), Here("works", 2));
    }
    #[test]
    fn only_ordinary_launches_follow_desktops() {
        for flag in [
            "--home",
            instance::TASKBAR_WINDOW_ARG,
            instance::NEW_WINDOW_ARG,
            r"C:\VD-A",
        ] {
            assert!(launch(&["flutto".into(), flag.into()]))
        }
        for flag in [
            "--profile=main",
            "--quit",
            "--api",
            "--after-update",
            "--flutto-dialog-host",
        ] {
            assert!(!launch(&["flutto".into(), flag.into()]))
        }
    }
}
