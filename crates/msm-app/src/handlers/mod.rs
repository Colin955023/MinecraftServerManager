//! 桌面主視窗各頁面回呼註冊模組。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use msm_app::app_shell::AppShellState;
use msm_app::mods_page::ModInstallQueue;
use msm_app::monitor_view::ServerMonitorSession;
use msm_infra::updater::AvailableUpdateInfo;
use msm_win32::{RectPx, WindowVisualCapabilities};

use crate::{MainWindow, PendingConfirmAction};

pub(crate) mod confirm;
pub(crate) mod create;
pub(crate) mod java_settings;
pub(crate) mod manage;
pub(crate) mod mods;
pub(crate) mod monitor;

/// 共用回呼註冊上下文（借用自 `run_gui`）。
pub(crate) struct AppContext<'a> {
    pub(crate) window: &'a MainWindow,
    pub(crate) state: &'a Rc<RefCell<AppShellState>>,
    pub(crate) monitor: &'a Rc<RefCell<Option<ServerMonitorSession>>>,
    pub(crate) background_monitors: &'a Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    pub(crate) mods_queue: &'a Rc<RefCell<ModInstallQueue>>,
    pub(crate) mods_keyword: &'a Rc<RefCell<String>>,
    pub(crate) mods_status_filter: &'a Rc<RefCell<i32>>,
    pub(crate) pending_confirm: &'a Rc<RefCell<Option<PendingConfirmAction>>>,
    pub(crate) pending_update: &'a Arc<Mutex<Option<AvailableUpdateInfo>>>,
    pub(crate) restored_bounds: &'a Rc<RefCell<Option<RectPx>>>,
    pub(crate) caps: WindowVisualCapabilities,
}

/// 依序註冊所有頁面之 Slint 回呼，並回傳須隨主視窗存活的週期計時器。
pub(crate) fn register_all(ctx: &AppContext<'_>) -> Vec<slint::Timer> {
    create::register(ctx);
    manage::register(ctx);
    let timers = monitor::register(ctx);
    mods::register(ctx);
    java_settings::register(ctx);
    confirm::register(ctx);
    timers
}
