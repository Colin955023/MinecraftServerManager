use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use msm_app::monitor_view::ServerMonitorSession;
use msm_core::RunningServerRegistryPort;
use msm_infra::logging::AppLogger;

pub(crate) struct PendingLiveBackup {
    pub(crate) server_name: String,
    pub(crate) root: PathBuf,
    pub(crate) user_dir: PathBuf,
    pub(crate) retention: u32,
    pub(crate) note: Option<String>,
    pub(crate) deadline: Instant,
    pub(crate) fell_back_save_all: bool,
    pub(crate) scheduled_key: Option<String>,
    pub(crate) coordinator: msm_core::LiveBackupCoordinator,
}

impl PendingLiveBackup {
    pub(crate) fn new(
        server_name: String,
        root: PathBuf,
        user_dir: PathBuf,
        retention: u32,
        scheduled_key: Option<String>,
    ) -> (Self, Vec<&'static str>) {
        let mut coordinator = msm_core::LiveBackupCoordinator::new(Duration::from_secs(30));
        let mut cmds = Vec::with_capacity(2);
        if let Ok(pause_cmd) = coordinator.begin_pause_save() {
            cmds.push(pause_cmd);
        }
        if let Ok(flush_cmd) = coordinator.begin_flush_save() {
            cmds.push(flush_cmd);
        }
        let job = Self {
            server_name,
            root,
            user_dir,
            retention,
            note: None,
            deadline: Instant::now() + coordinator.save_timeout(),
            fell_back_save_all: false,
            scheduled_key,
            coordinator,
        };
        (job, cmds)
    }

    pub(crate) fn with_note(mut self, note: Option<String>) -> Self {
        self.note = note;
        self
    }
}

thread_local! {
    pub(crate) static PENDING_LIVE_BACKUPS: RefCell<Vec<PendingLiveBackup>> =
        const { RefCell::new(Vec::new()) };
    pub(crate) static ACTIVE_LIVE_BACKUPS: RefCell<HashSet<String>> =
        RefCell::new(HashSet::new());
    pub(crate) static PENDING_SAVE_ON_RETRY: RefCell<Vec<String>> =
        const { RefCell::new(Vec::new()) };
}

pub(crate) fn send_command_to_running_session(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    server_name: &str,
    cmd: &str,
) -> bool {
    if let Some(session) = monitor.borrow_mut().as_mut()
        && session.server_name().eq_ignore_ascii_case(server_name)
        && session.is_running()
    {
        return session.send_command(cmd).is_ok();
    }
    let key = server_name.to_ascii_lowercase();
    if let Some(session) = bg_monitors.borrow_mut().get_mut(&key)
        && session.is_running()
    {
        return session.send_command(cmd).is_ok();
    }
    false
}

pub(crate) fn is_server_running_in_monitors(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    server_name: &str,
) -> bool {
    monitor
        .borrow()
        .as_ref()
        .is_some_and(|s| s.server_name().eq_ignore_ascii_case(server_name) && s.is_running())
        || bg_monitors
            .borrow()
            .get(&server_name.to_ascii_lowercase())
            .is_some_and(ServerMonitorSession::is_running)
}

pub(crate) fn set_live_backup_active_logged(user_data_dir: &Path, server_name: &str, active: bool) {
    if let Err(err) = msm_infra::RunningServerRegistry::with_win32(user_data_dir)
        .set_live_backup_active(server_name, active)
    {
        AppLogger::warn_with_detail(
            "backup",
            format!(
                "Failed to update live backup status flag (server={server_name}, active={active})"
            ),
            &err,
        );
    }
}
