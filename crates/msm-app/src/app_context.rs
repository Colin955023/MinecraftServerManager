//! 背景非同步任務互斥旗標與合併重跑槽位（集中管理，取代散落於 `main.rs` 的全域 `AtomicBool`）。

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::ui_task::AtomicFlagGuard;

const STATE_IDLE: u8 = 0;
const STATE_RUNNING: u8 = 1;
const STATE_PENDING: u8 = 2;

/// 單一互斥背景任務槽位（同時僅允許一個實例執行）。
pub(crate) struct ExclusiveTaskSlot {
    in_flight: AtomicBool,
}

impl ExclusiveTaskSlot {
    pub(crate) const fn new() -> Self {
        Self {
            in_flight: AtomicBool::new(false),
        }
    }

    /// 嘗試取得執行權；成功時回傳 panic-safe 守衛（請移入背景執行緒並持有至結束）。
    pub(crate) fn try_acquire(&'static self) -> Option<AtomicFlagGuard> {
        if self.in_flight.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(AtomicFlagGuard(&self.in_flight))
    }
}

/// `PendingTaskSlot` 執行守衛：
/// - 正常結束時呼叫 [`finish_and_take_pending`](Self::finish_and_take_pending) 原子轉回 `IDLE` 並回傳是否有排隊重跑。
/// - 若中途 panic / 提早 drop，會自動重設為 `IDLE`，避免狀態卡死。
pub(crate) struct PendingTaskGuard(&'static AtomicU8);

impl PendingTaskGuard {
    pub(crate) fn finish_and_take_pending(self) -> bool {
        let prev = self.0.swap(STATE_IDLE, Ordering::AcqRel);
        std::mem::forget(self);
        prev == STATE_PENDING
    }
}

impl Drop for PendingTaskGuard {
    fn drop(&mut self) {
        self.0.store(STATE_IDLE, Ordering::Release);
    }
}

/// 支援「執行中合併排隊（pending）」的單一原子狀態機任務槽位（杜絕跨執行緒 TOCTOU 漏重跑）。
pub(crate) struct PendingTaskSlot {
    state: AtomicU8,
}

impl PendingTaskSlot {
    pub(crate) const fn new() -> Self {
        Self {
            state: AtomicU8::new(STATE_IDLE),
        }
    }

    /// 原子嘗試取得執行權；若已在執行中則原子升級為 `PENDING` 並回傳 `None`。
    pub(crate) fn try_start_or_pend(&'static self) -> Option<PendingTaskGuard> {
        let prev = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| match cur {
                STATE_IDLE => Some(STATE_RUNNING),
                _ => Some(STATE_PENDING),
            })
            .ok()?;
        (prev == STATE_IDLE).then_some(PendingTaskGuard(&self.state))
    }
}

/// 全域背景任務狀態集中管理表。
pub(crate) struct BgTasks {
    pub(crate) update_check: ExclusiveTaskSlot,
    pub(crate) mods_queue: ExclusiveTaskSlot,
    pub(crate) server_size_scan: ExclusiveTaskSlot,
    pub(crate) server_runtime_refresh: ExclusiveTaskSlot,
    pub(crate) create_or_import: ExclusiveTaskSlot,
    pub(crate) data_dir_sizes: ExclusiveTaskSlot,
    pub(crate) network_probe: PendingTaskSlot,
    pub(crate) monitor_meta: PendingTaskSlot,
    pub(crate) edit_jvm_preview: PendingTaskSlot,
    pub(crate) backup_list: PendingTaskSlot,
    pub(crate) create_jvm_preview: PendingTaskSlot,
    pub(crate) queue_compat: PendingTaskSlot,
    pub(crate) mods_scan: PendingTaskSlot,
}

impl BgTasks {
    pub(crate) const fn new() -> Self {
        Self {
            update_check: ExclusiveTaskSlot::new(),
            mods_queue: ExclusiveTaskSlot::new(),
            server_size_scan: ExclusiveTaskSlot::new(),
            server_runtime_refresh: ExclusiveTaskSlot::new(),
            create_or_import: ExclusiveTaskSlot::new(),
            data_dir_sizes: ExclusiveTaskSlot::new(),
            network_probe: PendingTaskSlot::new(),
            monitor_meta: PendingTaskSlot::new(),
            edit_jvm_preview: PendingTaskSlot::new(),
            backup_list: PendingTaskSlot::new(),
            create_jvm_preview: PendingTaskSlot::new(),
            queue_compat: PendingTaskSlot::new(),
            mods_scan: PendingTaskSlot::new(),
        }
    }
}

pub(crate) static BG_TASKS: BgTasks = BgTasks::new();
