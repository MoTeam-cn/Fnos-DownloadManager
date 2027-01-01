//! Method classification for RPC visibility policy, required token scope and mutation.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    Public,
    Read,
    Add,
    Control,
    Manage,
    Hidden,
}

pub(super) fn policy_for(method: &str) -> Policy {
    match method {
        "aria2.getVersion" => Policy::Public,
        "aria2.tellActive"
        | "aria2.tellWaiting"
        | "aria2.tellStopped"
        | "aria2.tellStatus"
        | "aria2.getGlobalStat"
        | "aria2.getFiles"
        | "aria2.getUris"
        | "aria2.getOption"
        | "aria2.getGlobalOption"
        | "aria2.getPeers"
        | "aria2.getServers"
        | "aria2.getSessionInfo" => Policy::Read,
        "aria2.addUri" | "aria2.addTorrent" | "aria2.addMetalink" => Policy::Add,
        "aria2.pause"
        | "aria2.unpause"
        | "aria2.forcePause"
        | "aria2.pauseAll"
        | "aria2.unpauseAll"
        | "aria2.forcePauseAll"
        | "aria2.remove"
        | "aria2.forceRemove"
        | "aria2.removeDownloadResult"
        | "aria2.changePosition"
        | "aria2.changeUri" => Policy::Control,
        "aria2.changeOption"
        | "aria2.changeGlobalOption"
        | "aria2.saveSession"
        | "aria2.purgeDownloadResult" => Policy::Manage,
        _ => Policy::Hidden,
    }
}

pub(super) fn scope_for(policy: Policy) -> Option<&'static str> {
    match policy {
        Policy::Public | Policy::Hidden => None,
        Policy::Read => Some("read"),
        Policy::Add => Some("add"),
        Policy::Control => Some("control"),
        Policy::Manage => Some("manage"),
    }
}

pub(super) fn is_mutating(method: &str) -> bool {
    !matches!(
        method,
        "aria2.getVersion"
            | "aria2.tellActive"
            | "aria2.tellWaiting"
            | "aria2.tellStopped"
            | "aria2.tellStatus"
            | "aria2.getGlobalStat"
            | "aria2.getFiles"
            | "aria2.getUris"
            | "aria2.getOption"
            | "aria2.getGlobalOption"
            | "aria2.getPeers"
            | "aria2.getServers"
            | "aria2.getSessionInfo"
            | "aria2.saveSession"
    )
}
