use msm_app::i18n::UiLanguage;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::{MainWindow, Strings, ui_helpers::to_model};

fn str_model(items: &[&str]) -> ModelRc<SharedString> {
    to_model(items.iter().map(|s| SharedString::from(*s)).collect())
}

pub(crate) fn apply_strings(window: &MainWindow, lang: UiLanguage) {
    let s = window.global::<Strings>();
    s.set_is_english(lang.is_english());

    match lang {
        UiLanguage::ZhTw => apply_zh_tw(&s),
        UiLanguage::En => apply_en(&s),
    }
}

fn apply_zh_tw(s: &Strings<'_>) {
    // App & shell
    s.set_app_title("Minecraft 伺服器管理器".into());
    s.set_trial_badge("試用模式".into());
    s.set_busy_prefix("處理中：".into());
    s.set_busy_progress_prefix("處理中（".into());
    s.set_busy_progress_suffix("%）：".into());

    // Titlebar & navigation
    s.set_titlebar_back_label("返回上一頁".into());
    s.set_titlebar_forward_label("前往下一頁".into());
    s.set_titlebar_minimize_label("最小化".into());
    s.set_titlebar_maximize_label("最大化".into());
    s.set_titlebar_restore_label("還原".into());
    s.set_titlebar_close_label("關閉視窗".into());
    s.set_toast_close_label("關閉通知".into());

    s.set_nav_menu_heading("功能選單".into());
    s.set_nav_expand_label("展開導覽列".into());
    s.set_nav_collapse_label("收合導覽列".into());
    s.set_nav_create("建立伺服器".into());
    s.set_nav_manage("管理伺服器".into());
    s.set_nav_mods("模組管理".into());
    s.set_nav_java("Java 管理".into());
    s.set_nav_import("匯入伺服器".into());
    s.set_nav_open_folder("開啟資料夾".into());
    s.set_nav_settings("關於與設定".into());

    // Common buttons & placeholders
    s.set_common_confirm("確認".into());
    s.set_common_cancel("取消".into());
    s.set_common_close("關閉".into());
    s.set_common_browse("瀏覽...".into());
    s.set_common_reload("重新載入".into());
    s.set_common_refresh("重新整理".into());
    s.set_common_apply("套用".into());
    s.set_common_remove("移除".into());
    s.set_common_add("新增".into());
    s.set_common_auto_detect("自動偵測".into());
    s.set_common_select_all("全選".into());
    s.set_common_select_none("全不選".into());
    s.set_common_auto_latest("（自動選擇最新）".into());
    s.set_common_auto_latest_adopted("（自動採用最新版本）".into());
    s.set_common_calculating("計算中...".into());
    s.set_common_detecting("偵測中...".into());
    s.set_common_not_probed("尚未探測".into());

    // Initial setup dialog
    s.set_setup_welcome("歡迎使用 Minecraft 伺服器管理器".into());
    s.set_setup_desc("請先選擇用來存放所有 Minecraft 伺服器的主資料夾（系統會在該路徑下自動建立 servers 子資料夾，建議選擇空間充足的磁碟）。之後仍可在「管理伺服器」頁面中遷移。".into());
    s.set_setup_folder_label("伺服器存放資料夾".into());
    s.set_setup_folder_placeholder("例如：D:\\MinecraftServers".into());
    s.set_setup_browse_folder("瀏覽資料夾...".into());
    s.set_setup_trial_btn("試用模式".into());
    s.set_setup_confirm_btn("確認並開始使用".into());

    // Memory warning banner
    s.set_mem_warn_min_gt_max("⚠ 最小記憶體不可大於最大記憶體".into());
    s.set_mem_warn_exceeds_prefix("⚠ 最大記憶體超過系統實體總記憶體（".into());
    s.set_mem_warn_exceeds_suffix(" MB）".into());
    s.set_mem_warn_half_prefix("💡 建議最大記憶體不超過系統總記憶體的一半（".into());
    s.set_mem_warn_half_suffix(" MB），以免影響作業系統穩定度。".into());

    // Create page
    s.set_create_title("建立伺服器".into());
    s.set_create_subtitle("建立伺服器目錄、EULA 設定、啟動腳本並寫入 servers.json（支援 Paper、Fabric、Quilt、Forge、NeoForge）。".into());
    s.set_create_basic_heading("基本資訊".into());
    s.set_create_basic_root_prefix("伺服器將建立於根目錄：".into());
    s.set_create_name_label("伺服器名稱（必填）".into());
    s.set_create_name_placeholder("例如：MySurvival".into());
    s.set_create_mc_ver_label("Minecraft 版本（必填）".into());
    s.set_create_loader_label("載入器".into());
    s.set_create_loader_ver_selectable("載入器版本（Forge / NeoForge 可自選）".into());
    s.set_create_loader_ver_auto("載入器版本（自動採用最新版本）".into());
    s.set_create_mem_heading("記憶體與啟動設定".into());
    s.set_create_mem_subtitle("額外 JVM 參數會自動套用安全政策過濾，阻擋危險執行選項。".into());
    s.set_create_mem_max_label("最大記憶體（MB）".into());
    s.set_create_mem_min_label("最小記憶體（MB，選填）".into());
    s.set_create_jvm_rec_on(
        "已啟用內建推薦 JVM 最佳化參數（依 Java 版本自動填入 ZGC / G1GC）".into(),
    );
    s.set_create_jvm_rec_off("已停用內建推薦 JVM 參數（僅使用下方自訂參數）".into());
    s.set_create_jvm_args_rec_label(
        "JVM 參數（已自動填入推薦參數，可直接編輯或補充，建立時會寫入啟動腳本）".into(),
    );
    s.set_create_jvm_args_custom_label("自訂 JVM 參數（選填，建立時會寫入啟動腳本）".into());
    s.set_create_jvm_args_placeholder(
        "例如：-Dfile.encoding=UTF-8 -Duser.timezone=Asia/Taipei".into(),
    );
    s.set_create_java_path_label("Java 路徑（留空自動偵測，或瀏覽指定 java.exe）".into());
    s.set_create_java_path_placeholder("留空自動偵測相容 Java".into());
    s.set_create_eula_notice("建立伺服器時將預設同意 Minecraft EULA（寫入 eula=true）；請先行閱讀官方條款，本程式不負相關法律責任。".into());
    s.set_create_eula_link("閱讀 Minecraft EULA 條款 ↗".into());
    s.set_create_eula_link_a11y("開啟 Minecraft EULA 官方網頁".into());
    s.set_create_submit_btn("建立伺服器".into());
    s.set_create_reset_btn("重設表單".into());

    // Import page
    s.set_import_title("匯入伺服器".into());
    s.set_import_subtitle(
        "支援從既有資料夾、ZIP 壓縮檔（自動剝離單層外框）或 .mrpack 模組包匯入至伺服器根目錄。"
            .into(),
    );
    s.set_import_card_heading("來源類型與路徑".into());
    s.set_import_card_root_prefix("匯入目標根目錄：".into());
    s.set_import_kind_folder("既有資料夾".into());
    s.set_import_kind_zip("ZIP 壓縮檔".into());
    s.set_import_kind_mrpack(".mrpack 模組包".into());
    s.set_import_path_folder_label("來源資料夾完整路徑".into());
    s.set_import_path_zip_label("ZIP 壓縮檔完整路徑".into());
    s.set_import_path_mrpack_label(".mrpack 模組包完整路徑".into());
    s.set_import_path_folder_placeholder("例如：D:\\OldServers\\Survival".into());
    s.set_import_path_zip_placeholder("例如：D:\\Downloads\\server.zip".into());
    s.set_import_path_mrpack_placeholder("例如：D:\\Downloads\\pack.mrpack".into());
    s.set_import_name_label("匯入後伺服器名稱（預設帶入來源名稱）".into());
    s.set_import_name_placeholder("留空將自動使用資料夾／壓縮檔／模組包名稱".into());
    s.set_import_mc_ver_label("Minecraft 版本（選填，留空自動偵測）".into());
    s.set_import_mc_ver_placeholder("留空自動偵測，填入則直接使用".into());
    s.set_import_loader_label("載入器（選填，預設自動偵測）".into());
    s.set_import_loader_options(str_model(&[
        "自動偵測",
        "Paper",
        "Fabric",
        "Quilt",
        "Forge",
        "NeoForge",
    ]));
    s.set_import_mrpack_hint(
        "提示：.mrpack 會自動讀取 manifest 內的 Minecraft 版本與載入器，並安全解壓縮 overrides/。"
            .into(),
    );
    s.set_import_transfer_label("匯入檔案處理方式".into());
    s.set_import_transfer_copy("複製（保留原檔案）".into());
    s.set_import_transfer_move("遷移（匯入完成後刪除原檔案）".into());
    s.set_import_transfer_move_warn(
        "注意：遷移模式會在伺服器完整匯入並驗證成功後刪除原始資料夾或壓縮檔。".into(),
    );
    s.set_import_submit_btn("開始匯入".into());

    // Java page
    s.set_java_title("Java 管理".into());
    s.set_java_subtitle("掃描系統已安裝的 Java 執行環境（自動排除 Oracle javapath shim），並透過 winget 安裝或更新。".into());
    s.set_java_actions_heading("快速操作（winget）".into());
    s.set_java_default_hint(
        "建議保留 64 位元 Java 8、17 與 21 以對應不同時期的 Minecraft 版本。".into(),
    );
    s.set_java_rescan_btn("重新掃描系統 Java".into());
    s.set_java_check_updates_btn("檢查 winget 更新".into());
    s.set_java_install_btn("安裝選定版本".into());
    s.set_java_detected_prefix("已偵測的 Java 環境（".into());
    s.set_java_detected_suffix("）".into());
    s.set_java_empty_hint(
        "尚未偵測到 Java 或尚未執行掃描，請點選上方「重新掃描系統 Java」。".into(),
    );
    s.set_java_upgrade_btn("有新版・winget 更新".into());
    s.set_java_uninstall_btn("解除安裝".into());

    // Manage page
    s.set_manage_title("管理伺服器".into());
    s.set_manage_subtitle(
        "檢視已登記伺服器狀態、調整記憶體與 JVM 參數、編輯 server.properties、建立或還原備份。"
            .into(),
    );
    s.set_manage_stat_total("已登記伺服器".into());
    s.set_manage_stat_running("執行中伺服器".into());
    s.set_manage_stat_root("伺服器根目錄".into());
    s.set_manage_quick_heading("快速操作與根目錄遷移".into());
    s.set_manage_redetect_btn("重新偵測".into());
    s.set_manage_relocate_placeholder("輸入或選擇新的伺服器根目錄路徑以批次遷移...".into());
    s.set_manage_relocate_btn("遷移根目錄".into());
    s.set_manage_list_heading("伺服器清單".into());
    s.set_manage_list_empty(
        "尚未登記任何伺服器，請點選上方「建立伺服器」或「匯入伺服器」。".into(),
    );
    s.set_manage_list_hint("左鍵選取、點兩下開啟監控，右側與下方可執行各項管理操作。".into());
    s.set_manage_status_running("● 執行中".into());
    s.set_manage_status_stopped("○ 已停止".into());
    s.set_manage_integrity_ok("結構完整".into());
    s.set_manage_meta_size_label("容量".into());
    s.set_manage_btn_monitor("監控".into());
    s.set_manage_btn_open_dir("開啟目錄".into());
    s.set_manage_settings_prefix("伺服器設定：".into());
    s.set_manage_tab_basic("基本與 JVM".into());
    s.set_manage_tab_backup("備份與還原".into());
    s.set_manage_tab_upgrade("核心升級".into());
    s.set_manage_custom_java_label("自訂 Java 路徑（選填）".into());
    s.set_manage_backup_dir_label("外部備份目錄（選填）".into());
    s.set_manage_jvm_args_label("JVM 參數（選填）".into());
    s.set_manage_jvm_args_placeholder("例如：-Dfile.encoding=UTF-8".into());
    s.set_manage_eula_accepted("已同意 Minecraft EULA（eula.txt = true）；請自行閱讀並遵守官方條款，本程式不負相關法律責任。".into());
    s.set_manage_eula_not_accepted("尚未同意 Minecraft EULA（eula.txt = false）；啟動前請先確認官方條款，本程式不負相關法律責任。".into());
    s.set_manage_btn_save("儲存設定".into());
    s.set_manage_btn_rebuild_script("重建啟動腳本".into());
    s.set_manage_delete_with_files("同時刪除資料夾".into());
    s.set_manage_delete_list_only("僅移除清單登記".into());
    s.set_manage_btn_delete_server("刪除伺服器".into());
    s.set_manage_backup_now_btn("立即建立備份".into());
    s.set_manage_backup_config_btn("僅備份設定".into());
    s.set_manage_backup_restore_btn("還原選定備份".into());
    s.set_manage_backup_delete_btn("刪除選定備份".into());
    s.set_manage_backup_schedule_label("排程備份：".into());
    s.set_manage_backup_schedule_a11y("排程備份頻率".into());
    s.set_manage_backup_interval_options(str_model(&[
        "關閉",
        "每 1 小時",
        "每 3 小時",
        "每 6 小時",
        "每 12 小時",
        "每 24 小時",
    ]));
    s.set_manage_backup_note_label("手動備註：".into());
    s.set_manage_backup_note_placeholder("選填：手動備份備註（如 更新前，最多 24 字）".into());
    s.set_manage_backup_note_a11y("手動備份備註".into());
    s.set_manage_backup_empty("目前尚無備份壓縮檔。".into());
    s.set_manage_upgrade_desc(
        "升級前會強制建立備份並驗證目標 Minecraft 版本所需 Java，若失敗會自動回復至原設定與備份。"
            .into(),
    );
    s.set_manage_upgrade_mc_label("目標 Minecraft 版本".into());
    s.set_manage_upgrade_loader_label("目標載入器版本".into());
    s.set_manage_upgrade_load_first("（請先點選載入版本）".into());
    s.set_manage_upgrade_execute_btn("執行安全升級".into());

    // Manage properties tab
    s.set_prop_tab_common("常用設定".into());
    s.set_prop_tab_advanced_prefix("進階設定 (".into());
    s.set_prop_save_btn("驗證並儲存".into());
    s.set_prop_port_label("伺服器埠號 (server-port)".into());
    s.set_prop_max_players_label("人數上限 (max-players)".into());
    s.set_prop_gamemode_label("預設遊戲模式 (gamemode)".into());
    s.set_prop_gamemode_options(str_model(&[
        "生存 (survival)",
        "創造 (creative)",
        "冒險 (adventure)",
        "旁觀 (spectator)",
    ]));
    s.set_prop_difficulty_label("遊戲難度 (difficulty)".into());
    s.set_prop_difficulty_options(str_model(&[
        "和平 (peaceful)",
        "簡單 (easy)",
        "普通 (normal)",
        "困難 (hard)",
    ]));
    s.set_prop_motd_label("伺服器簡介 (motd)".into());
    s.set_prop_view_distance_label("視距 (view-distance)".into());
    s.set_prop_sim_distance_label("模擬距離 (simulation-distance)".into());
    s.set_prop_level_name_label("世界名稱 (level-name)".into());
    s.set_prop_level_seed_label("世界種子碼 (level-seed)".into());
    s.set_prop_level_seed_placeholder("留空隨機產生".into());
    s.set_prop_online_mode_label("正版驗證 (online-mode)".into());
    s.set_prop_whitelist_label("白名單 (white-list)".into());
    s.set_prop_pvp_label("允許 PVP (pvp)".into());
    s.set_prop_allow_flight_label("允許飛行 (allow-flight)".into());
    s.set_prop_cmd_block_label("指令方塊 (enable-command-block)".into());
    s.set_prop_hardcore_label("極限模式 (hardcore)".into());
    s.set_prop_category_options(str_model(&[
        "全部分類",
        "基本設定",
        "遊戲設定",
        "世界設定",
        "網路與安全",
        "遠端與進階",
        "自訂屬性",
    ]));
    s.set_prop_search_placeholder(
        "搜尋進階屬性名稱或說明（例如：rcon、spawn、resource-pack）...".into(),
    );
    s.set_prop_search_empty("找不到符合篩選條件的進階設定項目。".into());

    // Mods page
    s.set_mods_title("模組與外掛管理".into());
    s.set_mods_subtitle(
        "管理伺服器 mods/ 與 plugins/ 目錄、快速啟用／停用、4 格式匯出與本機 JAR 安裝佇列。".into(),
    );
    s.set_mods_no_target("尚未選取目標伺服器".into());
    s.set_mods_target_prefix("目前目標：".into());
    s.set_mods_no_target_hint("請先建立或匯入伺服器。".into());
    s.set_mods_content_dir_prefix("內容目錄：".into());
    s.set_mods_no_server("（無可用伺服器）".into());
    s.set_mods_rescan_btn("重新掃描".into());
    s.set_mods_open_dir_btn("開啟內容目錄".into());
    s.set_mods_channel_a11y("發行通道篩選".into());
    s.set_mods_channel_options(str_model(&["全部通道", "Release", "Beta", "Alpha"]));
    s.set_mods_check_updates_selected_prefix("檢查更新 (已勾選 ".into());
    s.set_mods_check_updates_default("檢查更新 (Modrinth)".into());
    s.set_mods_delete_selected_prefix("刪除 (已勾選 ".into());
    s.set_mods_delete_default("刪除已選".into());
    s.set_mods_tab_installed_prefix("已安裝清單 (".into());
    s.set_mods_tab_queue_prefix("安裝佇列 (".into());
    s.set_mods_tab_modrinth("網路瀏覽 (Modrinth)".into());
    s.set_mods_installed_heading("已安裝項目".into());
    s.set_mods_search_placeholder("搜尋名稱、ID 或檔名...".into());
    s.set_mods_status_options(str_model(&["全部", "已啟用", "已停用"]));
    s.set_mods_enable_all_btn("全部啟用".into());
    s.set_mods_disable_all_btn("全部停用".into());
    s.set_mods_export_label("匯出：".into());
    s.set_mods_export_txt_btn("匯出 TXT".into());
    s.set_mods_export_json_btn("匯出 JSON".into());
    s.set_mods_export_html_btn("匯出 HTML".into());
    s.set_mods_export_xlsx_btn("匯出 XLSX".into());
    s.set_mods_updates_found_prefix("偵測到 ".into());
    s.set_mods_updates_found_suffix(" 個可用更新".into());
    s.set_mods_open_updates_btn("開啟更新勾選視窗".into());
    s.set_mods_compat_heading("相容性與相依性檢查提醒（已比對全部本地模組）：".into());
    s.set_mods_installed_empty("目錄內尚無符合條件的 .jar 或 .jar.disabled 檔案。".into());
    s.set_mods_state_enabled("已啟用".into());
    s.set_mods_state_disabled("已停用".into());
    s.set_mods_btn_reveal("顯示".into());
    s.set_mods_btn_copy("複製".into());
    s.set_mods_btn_web("網頁".into());
    s.set_mods_btn_enable("啟用".into());
    s.set_mods_btn_disable("停用".into());
    s.set_mods_queue_heading("安裝佇列".into());
    s.set_mods_queue_subtitle(
        "將本機 .jar 加入佇列後批次安裝至目前伺服器的 mods/ 或 plugins/ 目錄。".into(),
    );
    s.set_mods_queue_placeholder("輸入或選擇本機 .jar 檔案完整路徑...".into());
    s.set_mods_enqueue_btn("加入佇列".into());
    s.set_mods_run_queue_btn("執行安裝".into());
    s.set_mods_import_list_btn("從清單匯入".into());
    s.set_mods_clear_queue_btn("清除已完成".into());
    s.set_mods_queue_empty("目前佇列為空。".into());
    s.set_mods_modrinth_heading("網路瀏覽與安裝（Modrinth）".into());
    s.set_mods_modrinth_subtitle(
        "依目前目標伺服器的載入器與 Minecraft 版本搜尋並安全下載驗證 SHA-512。".into(),
    );
    s.set_mods_modrinth_placeholder(
        "輸入關鍵字搜尋模組／外掛（例如：Sodium、Lithium、EssentialsX）...".into(),
    );
    s.set_mods_sort_options(str_model(&["相關度", "下載數", "更新時間", "最新發布"]));
    s.set_mods_search_btn("搜尋".into());
    s.set_mods_prev_page("← 上一頁".into());
    s.set_mods_next_page("下一頁 →".into());
    s.set_mods_page_prefix("第 ".into());
    s.set_mods_page_suffix(" 頁".into());
    s.set_mods_picker_prefix("選擇版本：".into());
    s.set_mods_picker_count_prefix("（共 ".into());
    s.set_mods_picker_count_suffix(" 個相容版本）".into());
    s.set_mods_picker_loader_prefix("載入器：".into());
    s.set_mods_picker_install_btn("安裝此版本".into());
    s.set_mods_modrinth_empty_no_server("請先選取目標伺服器。".into());
    s.set_mods_modrinth_empty_hint("輸入關鍵字並點選「搜尋」以瀏覽 Modrinth 專案。".into());
    s.set_mods_downloads_prefix("下載：".into());
    s.set_mods_versions_btn("版本與相依".into());
    s.set_mods_install_latest_btn("安裝最新版".into());
    s.set_mods_scroll_top_btn("↑ 回到頂部".into());
    s.set_mods_update_modal_prefix("模組更新檢查結果（共 ".into());
    s.set_mods_update_modal_suffix(" 個可更新）".into());
    s.set_mods_update_modal_hint("更新時將一併自動補齊勾選項目所缺少的必裝依賴".into());
    s.set_mods_update_apply_btn("一鍵更新所選".into());

    // Monitor page
    s.set_monitor_title("伺服器監控".into());
    s.set_monitor_title_prefix("伺服器監控：".into());
    s.set_monitor_status_ready("狀態：● 伺服器已就緒".into());
    s.set_monitor_status_starting("狀態：● 啟動執行中".into());
    s.set_monitor_status_stopped("狀態：○ 已停止".into());
    s.set_monitor_btn_start("啟動伺服器".into());
    s.set_monitor_btn_stop("停止伺服器".into());
    s.set_monitor_btn_kill("強制終止".into());
    s.set_monitor_stat_mem("記憶體使用".into());
    s.set_monitor_stat_cpu("CPU 使用率".into());
    s.set_monitor_stat_uptime("執行時間".into());
    s.set_monitor_stat_players("線上玩家".into());
    s.set_monitor_net_unavailable("無法取得位址".into());
    s.set_monitor_net_wifi_prefix("網路「".into());
    s.set_monitor_net_wifi_suffix("」".into());
    s.set_monitor_net_filter_a11y("網路位址篩選模式".into());
    s.set_monitor_network_filter_options(str_model(&[
        "自動（優先開啟埠）",
        "僅 VPN",
        "僅公網 IP",
        "僅區網",
    ]));
    s.set_monitor_net_candidates_a11y("候選網路位址".into());
    s.set_monitor_net_hide_ip("隱藏 IP".into());
    s.set_monitor_net_show_ip("顯示 IP".into());
    s.set_monitor_net_reprobe("重新探測".into());
    s.set_monitor_tab_console("主控台".into());
    s.set_monitor_tab_players_prefix("玩家列表與名單 (".into());
    s.set_monitor_tab_crashes_prefix("崩潰報告 (".into());
    s.set_monitor_console_heading("即時主控台".into());
    s.set_monitor_console_subtitle(
        "自動捲動至最新輸出；指令欄支援鍵盤 ↑／↓ 切換歷史指令，Ctrl+＋／－ 可調整字型大小。".into(),
    );
    s.set_monitor_log_level_a11y("日誌層級篩選".into());
    s.set_monitor_log_level_options(str_model(&["全部", "資訊", "警告", "錯誤"]));
    s.set_monitor_log_search_a11y("主控台關鍵字篩選".into());
    s.set_monitor_log_search_placeholder("關鍵字篩選（不分大小寫）...".into());
    s.set_monitor_auto_scroll("自動捲動".into());
    s.set_monitor_copy_logs("複製輸出".into());
    s.set_monitor_clear_logs("清除畫面".into());
    s.set_monitor_console_empty("尚無主控台輸出。".into());
    s.set_monitor_cmd_placeholder_running(
        "輸入伺服器指令（按 ↑／↓ 切換歷史指令，Enter 送出）...".into(),
    );
    s.set_monitor_cmd_placeholder_stopped("伺服器已停止，請先啟動伺服器後再輸入指令".into());
    s.set_monitor_send_cmd_btn("送出指令".into());
    s.set_monitor_roster_prefix("玩家列表（線上 ".into());
    s.set_monitor_roster_mid(" ／ 共 ".into());
    s.set_monitor_roster_suffix("）".into());
    s.set_monitor_roster_empty("目前尚無玩家紀錄。".into());
    s.set_monitor_roster_hint(
        "點選玩家名稱即可複製；右側按鈕可直接執行管理指令（OP、踢出、封鎖、封鎖 IP）。".into(),
    );
    s.set_monitor_player_online("● 線上".into());
    s.set_monitor_player_offline("○ 離線".into());
    s.set_monitor_player_banned_tag("[已封鎖]".into());
    s.set_monitor_btn_deop("取消 OP".into());
    s.set_monitor_btn_kick("踢出".into());
    s.set_monitor_btn_unban("解除封鎖".into());
    s.set_monitor_btn_ban("封鎖".into());
    s.set_monitor_btn_ban_ip("封鎖 IP".into());
    s.set_monitor_player_placeholder("新增玩家名稱".into());
    s.set_monitor_player_empty_list("無紀錄".into());
    s.set_monitor_ops_prefix("管理員 (".into());
    s.set_monitor_whitelist_prefix("白名單 (".into());
    s.set_monitor_banned_prefix("封鎖玩家 (".into());
    s.set_monitor_banned_ip_prefix("封鎖 IP (".into());
    s.set_monitor_banned_ip_placeholder("輸入 IP 或玩家名稱".into());
    s.set_monitor_crash_heading("崩潰報告 (crash-reports/)".into());
    s.set_monitor_crash_empty("目前尚無崩潰報告。".into());
    s.set_monitor_crash_hint("點選任一報告檔名檢視內容（上限 2 MB）。".into());
    s.set_monitor_crash_delete_btn("刪除選定報告".into());

    // Settings page
    s.set_settings_title("關於與設定".into());
    s.set_settings_subtitle(
        "檢視軟體資訊與授權，並調整外觀主題、強調色、提示音效、自動更新與備份策略。".into(),
    );
    s.set_settings_about_subtitle_prefix("Minecraft 伺服器管理工具（v".into());
    s.set_settings_about_subtitle_suffix("）".into());
    s.set_settings_dev_line("• 開發者：Colin955023".into());
    s.set_settings_arch_line("• 架構：Rust（edition 2024）+ Slint（x64）".into());
    s.set_settings_renderer_prefix("• 渲染後端：".into());
    s.set_settings_license_heading("授權條款".into());
    s.set_settings_license_gpl("• 採用 GNU General Public License v3.0（GPL-3.0-only）".into());
    s.set_settings_license_warranty("• 本程式不提供任何擔保（詳見 GPLv3 第 15、16 條）".into());
    s.set_settings_paths_heading("資料路徑".into());
    s.set_settings_open_data_dir_a11y("開啟主程式資料資料夾".into());
    s.set_settings_data_dir_prefix("主程式資料：".into());
    s.set_settings_cache_size_prefix("快取大小：cache ".into());
    s.set_settings_theme_heading("外觀主題".into());
    s.set_settings_theme_subtitle(
        "跟隨 Windows 深淺色設定，統一套用中性 Fluent 配色、圓角與內嵌向量圖示。".into(),
    );
    s.set_settings_theme_a11y("外觀主題模式".into());
    s.set_settings_theme_options(str_model(&["跟隨系統", "深色模式", "淺色模式"]));
    s.set_settings_scale_heading("介面縮放倍率".into());
    s.set_settings_scale_trial_hint(
        "試用模式期間不支援變更介面縮放倍率（變更需自動重新啟動程式，切換至正式模式後即可調整）。"
            .into(),
    );
    s.set_settings_scale_subtitle(
        "調整視窗與文字整體縮放比例（變更後會提示並自動重新啟動程式生效）。".into(),
    );
    s.set_settings_scale_a11y("介面縮放倍率".into());
    s.set_settings_follow_system("跟隨系統".into());
    s.set_settings_accent_heading("強調色".into());
    s.set_settings_accent_prefix("目前強調色：".into());
    s.set_settings_accent_suffix("（套用至導覽選取條、強調按鈕與焦點框）".into());
    s.set_settings_swatch_blue("經典藍".into());
    s.set_settings_swatch_green("翡翠綠".into());
    s.set_settings_swatch_purple("靛紫".into());
    s.set_settings_swatch_amber("琥珀橘".into());
    s.set_settings_swatch_red("珊瑚紅".into());
    s.set_settings_swatch_teal("青藍".into());
    s.set_settings_accent_apply_btn("套用色碼".into());
    s.set_settings_accent_reset_btn("還原預設".into());
    s.set_settings_sound_heading("提示音效".into());
    s.set_settings_sound_subtitle("操作完成、警告或錯誤時播放 Windows 系統提示音。".into());
    s.set_settings_sound_on("已啟用系統提示音".into());
    s.set_settings_sound_off("已關閉系統提示音".into());
    s.set_settings_sound_test_btn("試聽提示音".into());
    s.set_settings_update_heading("自動更新與備份".into());
    s.set_settings_update_subtitle(
        "僅信任 GitHub 不可變發行版本並驗證 SHA-256 與 64 位元 PE 標頭。".into(),
    );
    s.set_settings_update_on("自動檢查更新".into());
    s.set_settings_update_off("已停用自動更新".into());
    s.set_settings_update_check_btn("立即檢查更新".into());
    s.set_settings_update_apply_btn("下載並套用更新".into());
    s.set_settings_update_status_prefix("更新狀態：".into());
    s.set_settings_auto_backup_on("啟動伺服器前自動備份".into());
    s.set_settings_auto_backup_off("啟動前不自動備份".into());
    s.set_settings_retention_count_label("備份保留份數（1–100）：".into());
    s.set_settings_retention_days_label("備份保留天數（0=不限）：".into());
    s.set_settings_language_label("語言 / Language：".into());
    s.set_settings_language_a11y("介面語言".into());
    s.set_settings_language_options(str_model(&["跟隨系統", "繁體中文", "English"]));
}

fn apply_en(s: &Strings<'_>) {
    // App & shell
    s.set_app_title("Minecraft Server Manager".into());
    s.set_trial_badge("Trial Mode".into());
    s.set_busy_prefix("Working: ".into());
    s.set_busy_progress_prefix("Working (".into());
    s.set_busy_progress_suffix("%): ".into());

    // Titlebar & navigation
    s.set_titlebar_back_label("Back".into());
    s.set_titlebar_forward_label("Forward".into());
    s.set_titlebar_minimize_label("Minimize".into());
    s.set_titlebar_maximize_label("Maximize".into());
    s.set_titlebar_restore_label("Restore".into());
    s.set_titlebar_close_label("Close Window".into());
    s.set_toast_close_label("Dismiss Notification".into());

    s.set_nav_menu_heading("Menu".into());
    s.set_nav_expand_label("Expand Navigation".into());
    s.set_nav_collapse_label("Collapse Navigation".into());
    s.set_nav_create("Create Server".into());
    s.set_nav_manage("Manage Servers".into());
    s.set_nav_mods("Mods & Plugins".into());
    s.set_nav_java("Java Manager".into());
    s.set_nav_import("Import Server".into());
    s.set_nav_open_folder("Open Folder".into());
    s.set_nav_settings("About & Settings".into());

    // Common buttons & placeholders
    s.set_common_confirm("Confirm".into());
    s.set_common_cancel("Cancel".into());
    s.set_common_close("Close".into());
    s.set_common_browse("Browse...".into());
    s.set_common_reload("Reload".into());
    s.set_common_refresh("Refresh".into());
    s.set_common_apply("Apply".into());
    s.set_common_remove("Remove".into());
    s.set_common_add("Add".into());
    s.set_common_auto_detect("Auto-detect".into());
    s.set_common_select_all("Select All".into());
    s.set_common_select_none("Deselect All".into());
    s.set_common_auto_latest("(Auto latest)".into());
    s.set_common_auto_latest_adopted("(Auto-select latest)".into());
    s.set_common_calculating("Calculating...".into());
    s.set_common_detecting("Detecting...".into());
    s.set_common_not_probed("Not probed yet".into());

    // Initial setup dialog
    s.set_setup_welcome("Welcome to Minecraft Server Manager".into());
    s.set_setup_desc("Choose a main folder to store your Minecraft servers (a servers subfolder will be created automatically; pick a drive with plenty of space). You can relocate it later from Manage Servers.".into());
    s.set_setup_folder_label("Server Storage Folder".into());
    s.set_setup_folder_placeholder("e.g., D:\\MinecraftServers".into());
    s.set_setup_browse_folder("Browse Folder...".into());
    s.set_setup_trial_btn("Trial Mode".into());
    s.set_setup_confirm_btn("Confirm & Get Started".into());

    // Memory warning banner
    s.set_mem_warn_min_gt_max("⚠ Minimum memory cannot exceed maximum memory".into());
    s.set_mem_warn_exceeds_prefix("⚠ Maximum memory exceeds total physical RAM (".into());
    s.set_mem_warn_exceeds_suffix(" MB)".into());
    s.set_mem_warn_half_prefix("💡 Recommended max memory is at most half of system RAM (".into());
    s.set_mem_warn_half_suffix(" MB) to keep Windows stable.".into());

    // Create page
    s.set_create_title("Create Server".into());
    s.set_create_subtitle("Create server directory, EULA config, launch script, and register in servers.json (Paper, Fabric, Quilt, Forge, NeoForge).".into());
    s.set_create_basic_heading("Basic Info".into());
    s.set_create_basic_root_prefix("Servers root directory: ".into());
    s.set_create_name_label("Server Name (required)".into());
    s.set_create_name_placeholder("e.g., MySurvival".into());
    s.set_create_mc_ver_label("Minecraft Version (required)".into());
    s.set_create_loader_label("Loader".into());
    s.set_create_loader_ver_selectable("Loader Version (selectable for Forge / NeoForge)".into());
    s.set_create_loader_ver_auto("Loader Version (auto-select latest)".into());
    s.set_create_mem_heading("Memory & Launch Settings".into());
    s.set_create_mem_subtitle(
        "Extra JVM arguments are automatically filtered by security policy to block unsafe flags."
            .into(),
    );
    s.set_create_mem_max_label("Max Memory (MB)".into());
    s.set_create_mem_min_label("Min Memory (MB, optional)".into());
    s.set_create_jvm_rec_on(
        "Built-in recommended JVM tuning enabled (auto ZGC / G1GC by Java version)".into(),
    );
    s.set_create_jvm_rec_off(
        "Built-in recommended JVM tuning disabled (using custom arguments only)".into(),
    );
    s.set_create_jvm_args_rec_label(
        "JVM Arguments (pre-filled with recommended flags; editable and written to launch script)"
            .into(),
    );
    s.set_create_jvm_args_custom_label(
        "Custom JVM Arguments (optional; written to launch script)".into(),
    );
    s.set_create_jvm_args_placeholder("e.g., -Dfile.encoding=UTF-8 -Duser.timezone=UTC".into());
    s.set_create_java_path_label(
        "Java Path (leave empty to auto-detect, or browse for java.exe)".into(),
    );
    s.set_create_java_path_placeholder("Leave empty to auto-detect compatible Java".into());
    s.set_create_eula_notice("Creating a server agrees to the Minecraft EULA by default (eula=true). Please read the official terms first; this app assumes no legal liability.".into());
    s.set_create_eula_link("Read Minecraft EULA ↗".into());
    s.set_create_eula_link_a11y("Open official Minecraft EULA webpage".into());
    s.set_create_submit_btn("Create Server".into());
    s.set_create_reset_btn("Reset Form".into());

    // Import page
    s.set_import_title("Import Server".into());
    s.set_import_subtitle("Import from an existing folder, ZIP archive (auto-strips single wrapper folder), or .mrpack modpack into the servers root.".into());
    s.set_import_card_heading("Source Type & Path".into());
    s.set_import_card_root_prefix("Import destination root: ".into());
    s.set_import_kind_folder("Existing Folder".into());
    s.set_import_kind_zip("ZIP Archive".into());
    s.set_import_kind_mrpack(".mrpack Modpack".into());
    s.set_import_path_folder_label("Source Folder Full Path".into());
    s.set_import_path_zip_label("ZIP Archive Full Path".into());
    s.set_import_path_mrpack_label(".mrpack Modpack Full Path".into());
    s.set_import_path_folder_placeholder("e.g., D:\\OldServers\\Survival".into());
    s.set_import_path_zip_placeholder("e.g., D:\\Downloads\\server.zip".into());
    s.set_import_path_mrpack_placeholder("e.g., D:\\Downloads\\pack.mrpack".into());
    s.set_import_name_label("Imported Server Name (defaults to source name)".into());
    s.set_import_name_placeholder("Leave empty to use folder / archive / modpack name".into());
    s.set_import_mc_ver_label("Minecraft Version (optional, auto-detected if empty)".into());
    s.set_import_mc_ver_placeholder("Leave empty to auto-detect, or enter explicitly".into());
    s.set_import_loader_label("Loader (optional, auto-detected by default)".into());
    s.set_import_loader_options(str_model(&[
        "Auto-detect",
        "Paper",
        "Fabric",
        "Quilt",
        "Forge",
        "NeoForge",
    ]));
    s.set_import_mrpack_hint("Tip: .mrpack automatically reads Minecraft version and loader from its manifest and safely extracts overrides/.".into());
    s.set_import_transfer_label("File Handling Mode".into());
    s.set_import_transfer_copy("Copy (keep original files)".into());
    s.set_import_transfer_move("Move (delete original after import)".into());
    s.set_import_transfer_move_warn("Warning: Move mode deletes the original folder or archive once the server is imported and verified.".into());
    s.set_import_submit_btn("Start Import".into());

    // Java page
    s.set_java_title("Java Manager".into());
    s.set_java_subtitle("Scan installed Java runtimes (excluding Oracle javapath shims) and install or update via winget.".into());
    s.set_java_actions_heading("Quick Actions (winget)".into());
    s.set_java_default_hint(
        "Keeping 64-bit Java 8, 17, and 21 is recommended for different Minecraft versions.".into(),
    );
    s.set_java_rescan_btn("Rescan System Java".into());
    s.set_java_check_updates_btn("Check winget Updates".into());
    s.set_java_install_btn("Install Selected".into());
    s.set_java_detected_prefix("Detected Java Runtimes (".into());
    s.set_java_detected_suffix(")".into());
    s.set_java_empty_hint(
        "No Java runtimes detected yet. Click \"Rescan System Java\" above.".into(),
    );
    s.set_java_upgrade_btn("Update via winget".into());
    s.set_java_uninstall_btn("Uninstall".into());

    // Manage page
    s.set_manage_title("Manage Servers".into());
    s.set_manage_subtitle("View registered servers, tune memory and JVM flags, edit server.properties, and manage backups or upgrades.".into());
    s.set_manage_stat_total("Registered Servers".into());
    s.set_manage_stat_running("Running Servers".into());
    s.set_manage_stat_root("Servers Root".into());
    s.set_manage_quick_heading("Quick Actions & Root Relocation".into());
    s.set_manage_redetect_btn("Redetect".into());
    s.set_manage_relocate_placeholder(
        "Enter or choose a new servers root directory to relocate...".into(),
    );
    s.set_manage_relocate_btn("Relocate Root".into());
    s.set_manage_list_heading("Server List".into());
    s.set_manage_list_empty(
        "No servers registered yet. Use Create Server or Import Server to get started.".into(),
    );
    s.set_manage_list_hint("Click to select, double-click to open monitor, or use the controls on the right and below.".into());
    s.set_manage_status_running("● Running".into());
    s.set_manage_status_stopped("○ Stopped".into());
    s.set_manage_integrity_ok("Healthy".into());
    s.set_manage_meta_size_label("Size".into());
    s.set_manage_btn_monitor("Monitor".into());
    s.set_manage_btn_open_dir("Open Folder".into());
    s.set_manage_settings_prefix("Server Settings: ".into());
    s.set_manage_tab_basic("Basic & JVM".into());
    s.set_manage_tab_backup("Backups".into());
    s.set_manage_tab_upgrade("Core Upgrade".into());
    s.set_manage_custom_java_label("Custom Java Path (optional)".into());
    s.set_manage_backup_dir_label("External Backup Folder (optional)".into());
    s.set_manage_jvm_args_label("JVM Arguments (optional)".into());
    s.set_manage_jvm_args_placeholder("e.g., -Dfile.encoding=UTF-8".into());
    s.set_manage_eula_accepted("Minecraft EULA accepted (eula.txt = true). Please comply with official terms; this app assumes no legal liability.".into());
    s.set_manage_eula_not_accepted("Minecraft EULA not accepted (eula.txt = false). Review official terms before starting; this app assumes no legal liability.".into());
    s.set_manage_btn_save("Save Settings".into());
    s.set_manage_btn_rebuild_script("Rebuild Script".into());
    s.set_manage_delete_with_files("Also delete folder".into());
    s.set_manage_delete_list_only("Unregister only".into());
    s.set_manage_btn_delete_server("Delete Server".into());
    s.set_manage_backup_now_btn("Backup Now".into());
    s.set_manage_backup_config_btn("Config Only".into());
    s.set_manage_backup_restore_btn("Restore Selected".into());
    s.set_manage_backup_delete_btn("Delete Selected".into());
    s.set_manage_backup_schedule_label("Schedule:".into());
    s.set_manage_backup_schedule_a11y("Scheduled backup interval".into());
    s.set_manage_backup_interval_options(str_model(&[
        "Off",
        "Every 1 hr",
        "Every 3 hrs",
        "Every 6 hrs",
        "Every 12 hrs",
        "Every 24 hrs",
    ]));
    s.set_manage_backup_note_label("Note:".into());
    s.set_manage_backup_note_placeholder(
        "Optional backup note (e.g. pre-update, max 24 chars)".into(),
    );
    s.set_manage_backup_note_a11y("Manual backup note".into());
    s.set_manage_backup_empty("No backup archives yet.".into());
    s.set_manage_upgrade_desc("A backup is created and Java compatibility is verified before upgrading. Failed upgrades automatically roll back.".into());
    s.set_manage_upgrade_mc_label("Target Minecraft Version".into());
    s.set_manage_upgrade_loader_label("Target Loader Version".into());
    s.set_manage_upgrade_load_first("(Click Refresh to load)".into());
    s.set_manage_upgrade_execute_btn("Run Safe Upgrade".into());

    // Manage properties tab
    s.set_prop_tab_common("Common".into());
    s.set_prop_tab_advanced_prefix("Advanced (".into());
    s.set_prop_save_btn("Validate & Save".into());
    s.set_prop_port_label("Server Port (server-port)".into());
    s.set_prop_max_players_label("Max Players (max-players)".into());
    s.set_prop_gamemode_label("Default Game Mode (gamemode)".into());
    s.set_prop_gamemode_options(str_model(&[
        "Survival (survival)",
        "Creative (creative)",
        "Adventure (adventure)",
        "Spectator (spectator)",
    ]));
    s.set_prop_difficulty_label("Difficulty (difficulty)".into());
    s.set_prop_difficulty_options(str_model(&[
        "Peaceful (peaceful)",
        "Easy (easy)",
        "Normal (normal)",
        "Hard (hard)",
    ]));
    s.set_prop_motd_label("MOTD (motd)".into());
    s.set_prop_view_distance_label("View Distance (view-distance)".into());
    s.set_prop_sim_distance_label("Simulation Distance (simulation-distance)".into());
    s.set_prop_level_name_label("Level Name (level-name)".into());
    s.set_prop_level_seed_label("Level Seed (level-seed)".into());
    s.set_prop_level_seed_placeholder("Leave empty for random".into());
    s.set_prop_online_mode_label("Online Mode (online-mode)".into());
    s.set_prop_whitelist_label("Whitelist (white-list)".into());
    s.set_prop_pvp_label("Allow PVP (pvp)".into());
    s.set_prop_allow_flight_label("Allow Flight (allow-flight)".into());
    s.set_prop_cmd_block_label("Command Blocks (enable-command-block)".into());
    s.set_prop_hardcore_label("Hardcore (hardcore)".into());
    s.set_prop_category_options(str_model(&[
        "All Categories",
        "General",
        "Gameplay",
        "World",
        "Network & Security",
        "Remote & Advanced",
        "Custom",
    ]));
    s.set_prop_search_placeholder(
        "Search property key or description (e.g., rcon, spawn, resource-pack)...".into(),
    );
    s.set_prop_search_empty("No advanced properties match the current filter.".into());

    // Mods page
    s.set_mods_title("Mods & Plugins".into());
    s.set_mods_subtitle("Manage mods/ and plugins/ folders, toggle items, export in 4 formats, and batch-install local JARs.".into());
    s.set_mods_no_target("No target server selected".into());
    s.set_mods_target_prefix("Target: ".into());
    s.set_mods_no_target_hint("Create or import a server first.".into());
    s.set_mods_content_dir_prefix("Content folder: ".into());
    s.set_mods_no_server("(No servers available)".into());
    s.set_mods_rescan_btn("Rescan".into());
    s.set_mods_open_dir_btn("Open Folder".into());
    s.set_mods_channel_a11y("Release channel filter".into());
    s.set_mods_channel_options(str_model(&["All Channels", "Release", "Beta", "Alpha"]));
    s.set_mods_check_updates_selected_prefix("Check Updates (".into());
    s.set_mods_check_updates_default("Check Updates (Modrinth)".into());
    s.set_mods_delete_selected_prefix("Delete (".into());
    s.set_mods_delete_default("Delete Selected".into());
    s.set_mods_tab_installed_prefix("Installed (".into());
    s.set_mods_tab_queue_prefix("Install Queue (".into());
    s.set_mods_tab_modrinth("Browse Modrinth".into());
    s.set_mods_installed_heading("Installed Items".into());
    s.set_mods_search_placeholder("Search name, ID, or filename...".into());
    s.set_mods_status_options(str_model(&["All", "Enabled", "Disabled"]));
    s.set_mods_enable_all_btn("Enable All".into());
    s.set_mods_disable_all_btn("Disable All".into());
    s.set_mods_export_label("Export:".into());
    s.set_mods_export_txt_btn("TXT".into());
    s.set_mods_export_json_btn("JSON".into());
    s.set_mods_export_html_btn("HTML".into());
    s.set_mods_export_xlsx_btn("XLSX".into());
    s.set_mods_updates_found_prefix("Found ".into());
    s.set_mods_updates_found_suffix(" available update(s)".into());
    s.set_mods_open_updates_btn("Open Update Picker".into());
    s.set_mods_compat_heading(
        "Compatibility & dependency notices (checked across all local mods):".into(),
    );
    s.set_mods_installed_empty("No matching .jar or .jar.disabled files in this folder.".into());
    s.set_mods_state_enabled("Enabled".into());
    s.set_mods_state_disabled("Disabled".into());
    s.set_mods_btn_reveal("Reveal".into());
    s.set_mods_btn_copy("Copy".into());
    s.set_mods_btn_web("Web".into());
    s.set_mods_btn_enable("Enable".into());
    s.set_mods_btn_disable("Disable".into());
    s.set_mods_queue_heading("Install Queue".into());
    s.set_mods_queue_subtitle(
        "Queue local .jar files for batch installation into the server's mods/ or plugins/ folder."
            .into(),
    );
    s.set_mods_queue_placeholder("Enter or browse for a local .jar file path...".into());
    s.set_mods_enqueue_btn("Add to Queue".into());
    s.set_mods_run_queue_btn("Install All".into());
    s.set_mods_import_list_btn("Import List".into());
    s.set_mods_clear_queue_btn("Clear Done".into());
    s.set_mods_queue_empty("Install queue is empty.".into());
    s.set_mods_modrinth_heading("Browse & Install (Modrinth)".into());
    s.set_mods_modrinth_subtitle(
        "Search by target server loader and Minecraft version, with SHA-512 verified downloads."
            .into(),
    );
    s.set_mods_modrinth_placeholder(
        "Search mods/plugins (e.g., Sodium, Lithium, EssentialsX)...".into(),
    );
    s.set_mods_sort_options(str_model(&["Relevance", "Downloads", "Updated", "Newest"]));
    s.set_mods_search_btn("Search".into());
    s.set_mods_prev_page("← Prev".into());
    s.set_mods_next_page("Next →".into());
    s.set_mods_page_prefix("Page ".into());
    s.set_mods_page_suffix("".into());
    s.set_mods_picker_prefix("Select Version: ".into());
    s.set_mods_picker_count_prefix(" (".into());
    s.set_mods_picker_count_suffix(" compatible)".into());
    s.set_mods_picker_loader_prefix("Loaders: ".into());
    s.set_mods_picker_install_btn("Install".into());
    s.set_mods_modrinth_empty_no_server("Select a target server first.".into());
    s.set_mods_modrinth_empty_hint("Enter a keyword and click Search to browse Modrinth.".into());
    s.set_mods_downloads_prefix("Downloads: ".into());
    s.set_mods_versions_btn("Versions".into());
    s.set_mods_install_latest_btn("Install Latest".into());
    s.set_mods_scroll_top_btn("↑ Back to Top".into());
    s.set_mods_update_modal_prefix("Mod Updates Found (".into());
    s.set_mods_update_modal_suffix(" available)".into());
    s.set_mods_update_modal_hint(
        "Missing required dependencies for checked items will be installed automatically.".into(),
    );
    s.set_mods_update_apply_btn("Update Selected".into());

    // Monitor page
    s.set_monitor_title("Server Monitor".into());
    s.set_monitor_title_prefix("Server Monitor: ".into());
    s.set_monitor_status_ready("Status: ● Ready".into());
    s.set_monitor_status_starting("Status: ● Starting".into());
    s.set_monitor_status_stopped("Status: ○ Stopped".into());
    s.set_monitor_btn_start("Start Server".into());
    s.set_monitor_btn_stop("Stop Server".into());
    s.set_monitor_btn_kill("Force Stop".into());
    s.set_monitor_stat_mem("Memory".into());
    s.set_monitor_stat_cpu("CPU Usage".into());
    s.set_monitor_stat_uptime("Uptime".into());
    s.set_monitor_stat_players("Online Players".into());
    s.set_monitor_net_unavailable("Address unavailable".into());
    s.set_monitor_net_wifi_prefix("Network \"".into());
    s.set_monitor_net_wifi_suffix("\"".into());
    s.set_monitor_net_filter_a11y("Network address filter mode".into());
    s.set_monitor_network_filter_options(str_model(&[
        "Auto (Open Port First)",
        "VPN Only",
        "Public IP Only",
        "LAN Only",
    ]));
    s.set_monitor_net_candidates_a11y("Candidate network addresses".into());
    s.set_monitor_net_hide_ip("Hide IP".into());
    s.set_monitor_net_show_ip("Show IP".into());
    s.set_monitor_net_reprobe("Reprobe".into());
    s.set_monitor_tab_console("Console".into());
    s.set_monitor_tab_players_prefix("Players & Lists (".into());
    s.set_monitor_tab_crashes_prefix("Crash Reports (".into());
    s.set_monitor_console_heading("Live Console".into());
    s.set_monitor_console_subtitle(
        "Auto-scrolls to latest output. Press ↑/↓ for command history and Ctrl++/− to resize font."
            .into(),
    );
    s.set_monitor_log_level_a11y("Log level filter".into());
    s.set_monitor_log_level_options(str_model(&["All", "Info", "Warn", "Error"]));
    s.set_monitor_log_search_a11y("Console keyword filter".into());
    s.set_monitor_log_search_placeholder("Filter by keyword (case-insensitive)...".into());
    s.set_monitor_auto_scroll("Auto-scroll".into());
    s.set_monitor_copy_logs("Copy Output".into());
    s.set_monitor_clear_logs("Clear".into());
    s.set_monitor_console_empty("No console output yet.".into());
    s.set_monitor_cmd_placeholder_running(
        "Enter server command (↑/↓ for history, Enter to send)...".into(),
    );
    s.set_monitor_cmd_placeholder_stopped(
        "Server is stopped. Start the server before sending commands.".into(),
    );
    s.set_monitor_send_cmd_btn("Send".into());
    s.set_monitor_roster_prefix("Players (Online ".into());
    s.set_monitor_roster_mid(" / Total ".into());
    s.set_monitor_roster_suffix(")".into());
    s.set_monitor_roster_empty("No player records yet.".into());
    s.set_monitor_roster_hint(
        "Click a player name to copy; use buttons on the right for OP, Kick, Ban, or Ban IP."
            .into(),
    );
    s.set_monitor_player_online("● Online".into());
    s.set_monitor_player_offline("○ Offline".into());
    s.set_monitor_player_banned_tag("[Banned]".into());
    s.set_monitor_btn_deop("De-OP".into());
    s.set_monitor_btn_kick("Kick".into());
    s.set_monitor_btn_unban("Unban".into());
    s.set_monitor_btn_ban("Ban".into());
    s.set_monitor_btn_ban_ip("Ban IP".into());
    s.set_monitor_player_placeholder("Add player name".into());
    s.set_monitor_player_empty_list("None".into());
    s.set_monitor_ops_prefix("Operators (".into());
    s.set_monitor_whitelist_prefix("Whitelist (".into());
    s.set_monitor_banned_prefix("Banned Players (".into());
    s.set_monitor_banned_ip_prefix("Banned IPs (".into());
    s.set_monitor_banned_ip_placeholder("Enter IP or player name".into());
    s.set_monitor_crash_heading("Crash Reports (crash-reports/)".into());
    s.set_monitor_crash_empty("No crash reports found.".into());
    s.set_monitor_crash_hint("Click any report filename to view contents (up to 2 MB).".into());
    s.set_monitor_crash_delete_btn("Delete Report".into());

    // Settings page
    s.set_settings_title("About & Settings".into());
    s.set_settings_subtitle("View app info and license, or customize theme, accent color, sound alerts, updates, and backups.".into());
    s.set_settings_about_subtitle_prefix("Minecraft Server Manager (v".into());
    s.set_settings_about_subtitle_suffix(")".into());
    s.set_settings_dev_line("• Developer: Colin955023".into());
    s.set_settings_arch_line("• Stack: Rust (edition 2024) + Slint (x64)".into());
    s.set_settings_renderer_prefix("• Renderer: ".into());
    s.set_settings_license_heading("License".into());
    s.set_settings_license_gpl(
        "• Licensed under GNU General Public License v3.0 (GPL-3.0-only)".into(),
    );
    s.set_settings_license_warranty(
        "• Provided without any warranty (see GPLv3 Sections 15 & 16)".into(),
    );
    s.set_settings_paths_heading("Data Paths".into());
    s.set_settings_open_data_dir_a11y("Open app data folder".into());
    s.set_settings_data_dir_prefix("App data: ".into());
    s.set_settings_cache_size_prefix("Cache size: cache ".into());
    s.set_settings_theme_heading("Appearance".into());
    s.set_settings_theme_subtitle("Follows Windows light/dark theme with neutral Fluent colors, rounded corners, and vector icons.".into());
    s.set_settings_theme_a11y("Appearance theme mode".into());
    s.set_settings_theme_options(str_model(&["Follow System", "Dark Mode", "Light Mode"]));
    s.set_settings_scale_heading("UI Scale".into());
    s.set_settings_scale_trial_hint("UI scaling cannot be changed in Trial Mode (requires an automatic restart; switch to regular mode first).".into());
    s.set_settings_scale_subtitle(
        "Adjust overall window and text scale (prompts for an automatic restart to take effect)."
            .into(),
    );
    s.set_settings_scale_a11y("UI scale factor".into());
    s.set_settings_follow_system("Follow System".into());
    s.set_settings_accent_heading("Accent Color".into());
    s.set_settings_accent_prefix("Current accent: ".into());
    s.set_settings_accent_suffix(
        " (used for nav indicator, primary buttons, and focus rings)".into(),
    );
    s.set_settings_swatch_blue("Classic Blue".into());
    s.set_settings_swatch_green("Emerald".into());
    s.set_settings_swatch_purple("Indigo".into());
    s.set_settings_swatch_amber("Amber".into());
    s.set_settings_swatch_red("Coral".into());
    s.set_settings_swatch_teal("Teal".into());
    s.set_settings_accent_apply_btn("Apply Hex".into());
    s.set_settings_accent_reset_btn("Reset Default".into());
    s.set_settings_sound_heading("Sound Alerts".into());
    s.set_settings_sound_subtitle(
        "Play Windows system sounds on task completion, warnings, or errors.".into(),
    );
    s.set_settings_sound_on("System sound alerts enabled".into());
    s.set_settings_sound_off("System sound alerts disabled".into());
    s.set_settings_sound_test_btn("Test Sound".into());
    s.set_settings_update_heading("Auto-Update & Backups".into());
    s.set_settings_update_subtitle(
        "Trusts only immutable GitHub Releases with SHA-256 and 64-bit PE header verification."
            .into(),
    );
    s.set_settings_update_on("Check for updates automatically".into());
    s.set_settings_update_off("Auto-update check disabled".into());
    s.set_settings_update_check_btn("Check Now".into());
    s.set_settings_update_apply_btn("Download & Update".into());
    s.set_settings_update_status_prefix("Update status: ".into());
    s.set_settings_auto_backup_on("Auto-backup before server start".into());
    s.set_settings_auto_backup_off("No auto-backup before start".into());
    s.set_settings_retention_count_label("Backup retention count (1–100):".into());
    s.set_settings_retention_days_label("Backup retention days (0=unlimited):".into());
    s.set_settings_language_label("Language / 語言:".into());
    s.set_settings_language_a11y("Interface language".into());
    s.set_settings_language_options(str_model(&["Follow System", "繁體中文", "English"]));
}
