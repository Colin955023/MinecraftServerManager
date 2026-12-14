# Minecraft 伺服器管理器技術手冊

## 技術堆疊

| 領域 | 技術 |
|---|---|
| 平台 | .NET 10、C# 14，僅 Windows 11（`Directory.Build.props`） |
| 介面 | 原生 WinUI 3、CommunityToolkit.Mvvm、`{x:Bind}`、深淺色主題 |
| JSON | `System.Text.Json` 來源產生器（A5） |
| 網路 | `IHttpPort`；僅 HTTPS 公開位址（A4），鎖定 TLS 1.2／1.3（`SslProtocols.Tls12 | SslProtocols.Tls13`），停用 Proxy，解析位址全數須公開；IPv6／IPv4 交錯每 250 ms 錯開連線（RFC 8305）；同主機連續 3 次傳輸失敗或重試後仍為 5xx 即熔斷 30 秒；連線池閒置 45 秒關閉、同主機最多 10 條連線 |
| 行程 | `IProcessRunner`、`IExternalLauncher`（A3）；短命工具行程透過 `ProcessStartSpec.KillOnParentExit` 綁定 Win32 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）隨主程式結束自動清理 |
| 正規表示式 | `[GeneratedRegex]` |
| 測試 | xUnit v3、架構規則 A1～A45；不連網 |
| 發布 | NativeAOT、完整裁剪、ZIP（解壓縮即可使用） |

## 專案分層

```text
src/
├─ MinecraftServerManager.App/             WinUI 視窗、View、控制項、平台實作（WinUiService、主題、音效）
├─ MinecraftServerManager.Presentation/    ViewModel、UI 介面、集合、排序與純呈現邏輯、組合根（無 WinUI 相依）
├─ MinecraftServerManager.Core/            工作流程、介面
├─ MinecraftServerManager.Domain/          領域實體、值物件、純邏輯
└─ MinecraftServerManager.Infrastructure/  檔案系統、網路、行程、Java 偵測
tests/
└─ MinecraftServerManager.UnitTests/       單元與架構測試（參考 Presentation，不參考 App）
```

相依方向：`App → Presentation / Core / Infrastructure`、`Presentation → Core / Infrastructure`、`Infrastructure → Core → Domain`（`App`、`Presentation` 與 `Infrastructure` 亦遞移使用 `Domain`）。

- **Domain**：不用 WinUI、檔案 I/O、網路或系統 API。
- **Core**：連接埠介面與工作流程（Java 分 `IJavaRuntimeDetector`／`IJavaInstaller`；行程分 `IProcessRunner`／`IProcessInspector`／`IExternalLauncher`）。
- **Infrastructure**：實作 Core 介面。
- **Presentation**：`AppCompositionRoot` 裝配服務（A33）；集中 ViewModel、集合、排序與無 WinUI 相依之呈現服務；UI 互動經五個細粒度介面（`IDialogService`、`INotificationService`、`IPickerService`、`IProgressService`、`IUiDispatcher`），檔案 I/O 經 Core 介面（A7、A29）。
- **App**：僅保留 WinUI 3 XAML 視窗／控制項與平台實作（`WinUiService`、`WindowChromeService`、`AccentColorService`、`WindowLayoutHelper`、`ModalWindowHost`、`AudioFeedback`）。
- **大型頁面**：每區塊一個子 ViewModel，由父 ViewModel 組合與釋放（管理頁 `List`／`Lifecycle`／`Backup`／`ServersRoot`；模組頁 `Local`／`Online`／`Queue`／`Updates` 共用 `ModsContext`），由 `PageViewModelFactory` 建立（A31）。
- **連續請求**：會競態的載入用 `SerialCancellation`，只套用最新結果。

## 關鍵設計

### 1. 安全檔案系統（SafeFileSystem）

- 依職責拆為 `PathResolver`、`TreeEnumerator`、`FileMutator`、`IO`、`HandleWrite`；路徑須在預期目錄內，負向邊界檢查採 `IsPathWithinOrUnsafe`（詞法與真實路徑驗證遇例外一律 Fail-closed），走訪時攔截符號連結與 Junction（`IsReparsePoint` 讀取失敗即拒絕，信任判斷用 `IsConfirmedReparsePoint`）。
- `OpenReadUnderHandle`、`SafeZipArchive.OpenReadForMetadataUnder` 與 `BoundedZipWriter.WriteFileUnder`／`TryWriteLiveFileUnder` 在受控根目錄下略過重複驗證上層目錄，根目錄真實路徑（`ResolveCanonicalReadRoot`）於批次外只解析一次（如模組掃描），降低走訪開銷；`OpenReadUnderHandle` 以控制代碼驗證非 reparse point 且最終路徑落於根目錄內。
- 解壓縮（`SafeZipArchive.Extract`／`ExtractSubtree`，共用 `ExtractMembers` 寫出迴圈）與目錄複製（`CopyEnumeratedTree`）改採 `ResolveRealDirectoryPath` 與 `OpenWriteUnderHandle`：透過 Win32 `CreateFileW`（`OPEN_ALWAYS | FILE_FLAG_OPEN_REPARSE_POINT`）、`GetFileInformationByHandle` 與 `GetFinalPathNameByHandleW` 驗證非 reparse point 且核心最終路徑嚴格落於根目錄內後，才依傳入預期長度（`expectedLength > 0`）預先配置長度或 `SetLength(0)` 截斷寫入。
- `EnumerateBoundedTree` 限制項目數與總大小。
- `AtomicFileWriter` 先寫暫存檔再替換；不可失敗者用 `WriteTextOrThrow`／`WriteJsonOrThrow`。
- `MovePath`／`MoveWithin`／`MoveWithinStrict` 共用 `MoveCore`，檔案暫時鎖定時重試。
- `SafeZipArchive` 驗證成員數、大小、符號連結與路徑衝突；壓縮比檢查超過 64 MB 的單一成員，以及全檔總解壓縮大小超過 64 MB 時的整體壓縮比。

### 2. 備份與還原

- 先解壓縮至暫存區驗證；覆蓋前建快照，失敗即回復，回復未完成則保留快照。
- `BoundedZipWriter`：已壓縮格式（`.jar`、`.zip`、`.gz`、`.png`、`.ogg`、`.webp` 等）不壓縮；其餘（含區域檔 `.mca`、`.mcr`）以最快壓縮。
- 還原前暫存 `logs/`、`crash-reports/`，完成後合併移回；伺服器資料夾不存在時於取得伺服器鎖後重建，還原失敗則移除這個新建的空資料夾。
- 保留份數可設定，超過刪最舊；`auto_backup_before_start` 控制啟動前備份（離線）。
- **執行中備份**：`LiveBackupCoordinator` 需伺服器已就緒；先在 `running_servers.json` 標記 `LiveBackupActive`，送 `save-off`、`save-all flush`，等 `Saved the game`／`Saved the world`（60 秒逾時中止；不支援 `flush` 時改送 `save-all`），以 `BackupMode.Live` 備份，`finally` 一定送 `save-on` 並清除標記。
- `BackupMode.Live`：以 `FileShare.ReadWrite | Delete` 開檔，只複製開檔時的長度；共用衝突或位元組範圍鎖定的檔案在建立成員前略過並回報（`ServerBackupResult.SkippedFiles`）；讀取中縮短或後段遭鎖定時只保留已讀內容並記錄警告，不中止備份（離線備份仍中止）；寫入器未完成即處置時，關閉失敗只記錄並一律刪除暫存 ZIP。`.lock`（含 `session.lock`）一律不備份。
- **排程定時備份**：`IScheduledBackupService`／`ScheduledBackupService` 依伺服器就緒狀態啟動或取消 `PeriodicTimer`（間隔 1、3、6、12 或 24 小時，設定存於 `ServerConfig.BackupIntervalHours`，0 為關閉且不寫入 `servers.json`），到期時委派 `LiveBackupCoordinator` 執行並於伺服器清單顯示下次備份倒數。

### 3. 伺服器管理

- **`ServerIntegrityService`**：依載入器全項檢查關鍵檔案與 `libraries/`（含 Forge `-shim.jar`／舊版差異、解包後 `libraries/` 與 `eula.txt`），並共用探測支援備份 ZIP 檢查；缺漏即停用啟動並於備份／還原前提示。
- **`ServerDirectorySizeService`**：背景計算，僅排除根層 `backups/`，同路徑並行共用結果；大小顯示用 `UnitFormatter.FormatBytes`。
- **`ServersRootRelocator`**：根目錄為「所選資料夾\servers」，目標須為空，失敗自動回復；原位置刪不掉的項目回報殘留路徑。
- **設定檔**：無法解析時以 `SafeFileSystem.TryPreserveCorruptFile` 另存 `.bad`；`ISettingsManager.Set*Async` 於背景執行緒依序寫入，呼叫端不自行 `Task.Run`。`server.properties` 用 `PropertiesDocumentCodec`、`ServerPropertiesMetadata`、`ServerPropertiesValidator`；RCON 弱密碼與 `online-mode=false` 顯示非阻斷警示。
- **`ServerManager`**：建立、刪除、更新、委派掃描；清單檔由 `ServerRegistryStore`、掃描由 `ServerScanWorkflow`（平行度上限 4）、匯入由 `ServerImportWorkflow` 與 `MrpackImportWorkflow`、核心升級由 `ServerUpgradeWorkflow` 負責。首次存取清理未完成暫存目錄；刪除時先移成 tombstone，清單移除失敗即以 `ServerTombstoneManager.RestoreTombstone` 移回；變更 Java 路徑與更新設定都先寫啟動腳本再寫清單；鍵控互斥用 `KeyedAsyncLock`；目錄經 `ServerSetupHelpers.ResolveServerDirectory` 解析。
- **核心一鍵升級**：`IServerUpgradeService`／`ServerUpgradeWorkflow` 與 `ServerUpgradePolicy` 僅支援 Paper、Fabric、Quilt、Forge、NeoForge 同載入器升級至較新 Minecraft 或載入器版本（原版伺服器於前置階段阻擋；原版 `server.jar` 僅供 Fabric／Quilt 需要時下載）；升級前停機並備份，舊核心移至 `.upgrade-old`（腳本備份至 `.scripts`，已存在 `.upgrade-old` 則拒絕）後原地安裝，經 `ServerIntegrityService` 結構檢查、更新腳本／設定並啟動 `ServerInitializationViewModel` 驗證就緒與正常結束才清除 `.upgrade-old`；失敗、驗證未過或取消則回復舊核心、腳本與設定（必要時清除不符自訂 Java）。
- **單服 Java**：`ServerConfig.JavaPath` 選填，經 `UpdateServerJavaPathAsync` 更新並重寫 `start_server.bat`；留空即自動偵測。
- **版本辨識**：`ServerInspector` 依 `version.json`、`MANIFEST.MF` 與載入器函式庫目錄判斷，語意統一用 `MinecraftVersionSemantics`；辨識不出即匯入失敗、掃描略過。
- **匯入**：資料夾／ZIP 拒絕同名非空資料夾、磁碟根目錄、存放根目錄或其上層（採 `IsPathWithinOrUnsafe` 檢查），遷移模式全部成功後才移除來源；`.mrpack` 由 `MrpackImportWorkflow` 搭配 `MrpackPackageReader` 解析 `modrinth.index.json`（僅支援 Paper、Fabric、Quilt、Forge、NeoForge，缺少受支援載入器相依者於前置階段阻擋）、安裝對應載入器核心、依主機白名單平行下載（同時 4 個）並僅驗證 SHA-512 與檔案大小（缺少有效 SHA-512 即拒絕；支援勾選可選項目），再以 `SafeZipArchive.ExtractSubtree` 套用 `overrides`／`server-overrides`；來源先複製為私有暫存檔再解析與解壓縮，`files[]` 與覆寫內容不得寫入受管頂層項目（啟動腳本、`server.jar`、`libraries/`），啟動腳本於最後產生，取消時清除暫存並重新擲出。

### 4. 執行階段與監控

- 每台伺服器一個 `IServerRuntime`，由 `IServerRuntimeHost` 管理；先觸發 `ServerStarted` 再啟動結束監控，行程立即結束時事件順序仍為啟動→結束；`stop` 無法送出時直接強制終止。
- **就緒**：輸出不分大小寫含 `"Done ("` 或 `"Done in "` 即設 `IsReady` 並觸發 `ServerReady`。
- **`ServerStartPreflight`**：連接埠衝突與啟動前備份。
- **`ServerStopCoordinator`**：先以 `LiveBackupCoordinator.BeginStopping` 登記停止中（期間拒絕新備份，排程備份直接略過），再等該伺服器的執行中備份結束，送 `stop` 後等 `ServerDefaults.GracefulStopTimeout`，逾時由使用者決定；`StopAllForShutdownAsync` 供關閉程式與自動更新共用，使用者確認後重新取得執行中清單。
- **`RunningServerRegistry`**：以 PID 與啟動時間登記，下次啟動偵測遺留行程；無權限查詢時保留紀錄；遺留行程帶 `LiveBackupActive` 時提醒自動存檔可能仍關閉。
- **主控台**：`LogLineBuffer` 批次排入 `BulkObservableCollection<ConsoleLogEntry>`，監控狀態拆分 `ConsoleLogStreamModel` 與 `OnlinePlayerTracker`；`ServerLogReader` 讀 `latest.log` 尾端；共用 `ConsoleLogListViewStyle` 與 `LogListAutoScroller`。`ConsoleLogEntry` 分一般／系統／警告／錯誤，供配色、搜尋與篩選（無等級標記且含 `Exception:` 的堆疊行視為錯誤，已標 INFO 的行不因內容變色）；視窗停用時降低統計頻率，最小化時暫停統計、還原時立即更新。
- **`StartScriptWriter` 與 `SafeScriptValidator`**：`StartScriptWriter` 唯一寫入 `start_server.bat`、`user_jvm_args.txt`；Java 用絕對路徑，路徑含批次特殊字元即拒絕；`SafeScriptValidator`（含 Java 快取載入與 `JavaRuntimeDetector` 掃描）拒絕 UNC（`\\...`）與裝置路徑（`\\?\`、`\\.\`），僅允許本機磁碟絕對路徑，且於任何檔案系統屬性讀取前即完成驗證；批次腳本檢驗亦拒絕未加引號之 `'/'` 命令分隔符與非法引號／括號字元，並以專用 JEP 293 `@argfile` 詞法解析器（跨行追蹤引號與反斜線逸出還原）檢驗引數檔。
- **JVM 參數**：`JvmOptionPolicy` 集中判斷拒絕規則，排除可執行外部命令或寫檔／改寫載入行為的選項（`@argfile`、`-XX:VMOptionsFile=`、`-javaagent:`、`-XX:ErrorFile=`、`-Djava.system.class.loader=`、`-Djava.library.path=`、`--patch-module`、`--upgrade-module-path`、`-XX:LogFile=`、`-XX:HeapDumpPath=`、`-XX:CompileCommandFile=`、`-XX:ArchiveClassesAtExit=`、`-XX:StartFlightRecording=`、`-XX:SharedArchiveFile=`、`-XX:ReplayDataFile=`、`-XX:DumpLoadedClassList=`、`-XX:FlightRecorderOptions=` 等）、非標準輸出 `-Xlog:`（僅放行無 output 區段或 `stdout`／`stderr` 且不含 `file=` 與路徑分隔符者）與批次特殊字元；`JvmArgsViewModel` 呼叫 `IsRejectedCustomArgument`，`ServerManager` 經 `StartScriptWriter.DescribeRejectedJvmArgument`（內部拆檢 `ContainsScriptUnsafeChars` 與 `IsCommandExecutionOption`），`ServerLaunchPlanner` 直接啟動時檢查 `IsCommandExecutionOption`。含空白且以反斜線結尾的參數一併拒絕。啟動伺服器、載入器安裝器與 Java 版本探測時都以 `JvmOptionPolicy.CreateJavaProcessEnvironment` 移除 `JAVA_TOOL_OPTIONS`、`JDK_JAVA_OPTIONS`、`_JAVA_OPTIONS`、`IBM_JAVA_OPTIONS`、`OPENJ9_JAVA_OPTIONS`，並於 `ServerLaunchPlanner.BuildJavaEnvironment` 清除 `MSM_*` 與常見敏感憑證環境變數。
- **Java 版本**：只依 Mojang 官方 JSON（`javaVersion.majorVersion`／`java_version.major`），未標註者為 Java 8。
- **主控台編碼**：`JvmOptionPolicy.AddUtf8EncodingArgs` 供伺服器與安裝器共用，補 `stdout`／`stderr` 與 `sun.*` 編碼屬性（使用者已設者略過）。
- **程式記錄檔**：`RotatingFileLoggerProvider` 將 Information 以下送入有界 Channel，由背景工作批次寫入；Warning 以上或佇列滿時於呼叫端先清空佇列再同步寫入並排清；輪替後清理（`PruneAfterRollover`）於背景執行，保留份數與 30 天上限並行。

### 5. 模組與外掛管理

- **目錄與安裝**：依載入器切換 `mods/` 或 `plugins/`（Paper），UI 用語隨之切換「模組／外掛」；本機檔案異動由 `LocalModFileMutator` 處理（`.jar`／`.jar.disabled`），線上安裝與相依下載由 `ModDownloadInstaller` 處理，匯入先寫暫存再原子替換。
- **掃描**：平行讀取；雜湊依大小與修改時間存於 `.modcache` 索引，清單顯示（`computeMissingHashes: false`）不計算未命中者，檢查更新、相依規劃與安裝前的完整掃描才補算並寫回；世代編號捨棄過期結果，單檔失敗只略過；描述檔依序檢查 `fabric.mod.json`、`quilt.mod.json`、`META-INF/neoforge.mods.toml`、`META-INF/mods.toml`、`paper-plugin.yml`、`plugin.yml`，全未命中後才查 `mcmod.info`。
- **`ModDependencyPlanner`**：Core 的 `InstalledModSnapshot` 契約代表一次性建立的唯讀已安裝模組索引；更新檢查於雜湊反查補齊平台 ID 後建立一份，供 4 路候選評估與後續相依解析共用，不跨檢查快取。逐層 BFS 同層最多 4 個並行查詢並依佇列順序套用；只計啟用中模組，不降級，無相容版本即不列入；Quilt 改查 Fabric，NeoForge 1.20.1 改查 Forge。
- **`ModrinthClient`**：拆分 `ModrinthBatchExecutor`（批次查詢）與 `ModrinthResponseCache`（專案版本清單 TTL 5 分鐘、上限 256 筆）；JSON 經 `JsonElementReader` 讀取，單筆異常只略過；載入器識別字用 `LoaderKinds.ToModrinthId`（含 Paper），演算法名稱用 `HashAlgorithmNames`；雜湊批次查詢回報是否完整。
- **`FlexVersion`**：移植自 Prism Launcher（GPL-3.0-only，見 `COPYING.md`）。
- **下載與限流**：須為官方 Modrinth CDN 且有雜湊；官方來源統一經 `TrustedHostPolicy`，`IHttpPort.DownloadAsync` 須傳入 `RedirectHostPolicy` 逐跳驗證重新導向主機。`HttpDownloadClient` 逾時為閒置逾時，無雜湊與 ETag 時不續傳，並接上 `HostRateLimitPacer`（`X-Ratelimit-Remaining < 5` 時依 `X-Ratelimit-Reset` 延後下筆同主機請求，上限 5 秒）。
- **`ModListExporter`**：TXT／HTML／JSON／XLSX；JSON 不寫 BOM，XLSX 經 `SanitizeSpreadsheetFormula`。
- **版本清單**：Manifest 快取旁存 ETag，304 時延長快取期限；抓取失敗或為空時用過期快取，且不回寫快取檔。
- **`LoaderInstallerService` 與 `TrustedArtifactDownloader`**：載入器核心安裝採 `LoaderDescriptor` 與 `Infrastructure/Loaders/Drivers/` 顯式註冊 5 策略驅動（Paper、Fabric、Quilt、Forge、NeoForge）；`ValidateVersionToken` 檢驗版號；Fabric／Quilt 查官方 Meta（快取 1 小時）並驗證網域與雜湊，取不到改用本機已驗證快取。`TrustedArtifactDownloader` 下載載入器構件與雜湊檔時依各官方載入器來源套用對應主機白名單重導向策略（`RedirectHostPolicy`）。Quilt 傳入 `--install-dir=.` 避開空白路徑缺陷，並於結束後確認啟動 JAR 確實產生。舊安裝器保留 Fabric／Quilt 1 份、Forge／NeoForge 5 份。進度用 `ProgressThrottle` 與 `ProgressMapping`。

### 6. 視窗與主題

- **對話框與大型視窗**：`ContentDialog` 經 `DialogStackCoordinator` 排隊（巢狀讓位實作 `INestableContentDialog`）。大型視窗 ViewModel 繼承 `DialogViewModelBase`（需未儲存提示者實作 `IUnsavedChangesPrompt`），標題、尺寸、關閉結果、未儲存提示、忙碌關閉攔截與排序退訂由 `ModalWindowHost.AttachDialog` 處理；命令內關閉用 `CloseDeferred`，延遲初始化用 `RunOnLoadedOnce`（A7、A14、A16、A40）。`TabViewItem` 內容停用 `x:Load`（不會實體化，且 `Window.Close` 擲 E_POINTER 異常結束）。
- **導覽**：`NavigationView` 依寬度收合，執行中台數用 `InfoBadge`。
- **表格**：虛擬化 `ListView`（`TableListViewStyle`）＋ `TableFrame`、`TableCell`、`SortableTableHeader`（A25）。
  - 列範本不宣告欄位，由 `TableFrame` 依表頭補齊；晚到的 `Unloaded` 以 `IsLoaded` 略過；`TableFrame.SortTarget` 指定 `TableSortTarget<T>`，重整後重套排序。
  - `TableCell`、`IconLabel` 以程式碼建立視覺樹（免逐一解析 XAML），設 `DotBrushKey` 才建立狀態圓點；ToolTip 隨文字變更重設以支援容器回收。
  - `TableFrame` 以 `ConditionalWeakTable` 追蹤已同步列，欄寬相同時不寫入；最後一欄設 `ShowSplitter="False"` 與 `TableCell.ShowRightBorder="False"`；空狀態用 `IsEmpty`／`EmptyText`（`UiBindHelpers.IsIdleEmpty`／`IsLoadedEmpty`）；與雙向 `SelectedItem` 同用的 `ItemsSource` 須為執行個體路徑。
- **鍵盤與無障礙**：F5 重新整理、Delete 刪除（`ScopeOwner` 限定）；清單互動用 `ListViewBehaviors`，文字框用 `TextBoxShortcuts`（`FocusOnCtrlF`、`EnterCommand`），不在 Code-behind 處理按鍵。清單、無標籤輸入框、進度列設 `AutomationProperties.Name`，狀態文字設 `LiveSetting`，裝飾圖示設 `AccessibilityView="Raw"`。
- **共用元件**：`IconLabel`、`IconMessageContent`、`LabeledValue`、`BusyStatusIndicator`、`StatusInfoBar`、`DialogFooterBar`；`PrimaryButtonStyle`／`DangerButtonStyle` 共用 `SolidButtonTemplate`。紅色用於刪除、封鎖、停止、重設；按鈕順序為主要、次要、取消。
- **外觀**：Mica、系統標題列、主題資源與字階 token（A16、A32、A34、A35）。`AccentColorService`（純色彩運算與系統色後備位於 `Presentation/Services/AccentColorMath`、`AccentPaletteResolver`）更新 App 強調色鍵與常用控制項輕量樣式鍵，文字以 `EnsureTextContrast` 確保 4.5:1。最小尺寸用 `WindowLayoutHelper.SetMinimumSizeDip`（對話視窗為預設尺寸 2/3，純換算位於 `Presentation/Services/WindowLayoutMath`），邊界用 `GetBounds`（A30）；重疊式展示器一律經 `WindowLayoutHelper.GetOverlappedPresenter` 取得（`Presenter is OverlappedPresenter` 在 NativeAOT 下恆為 false）；主控台固定深色。
- **通知與診斷**：ViewModel 僅注入所需細粒度 UI 介面（`IDialogService`、`INotificationService`、`IPickerService`、`IProgressService`、`IUiDispatcher`），通知一律呼叫 `UiServiceExtensions.Notify`（擴充 `INotificationService`；InfoBar：資訊／成功／警告，設定 `AutomationProperties.LiveSetting` 與 `LiveRegionChanged` 並在鍵盤聚焦時暫停自動關閉；對話框：錯誤）；外部開啟用 `UiServiceExtensions.*OrWarn`，停止前檢查用 `EnsureServerStopped`，進度用 `CreateProgress` 與 `CoalescingProgress`。音效開關由 `AboutPreferencesViewModel.IsSoundEffectsEnabled` 控制 `AudioFeedback`；`AudioFeedback` 由 `App.OnLaunched` 建立單一執行個體並注入 `MainWindow` 與 `WinUiService`。`CrashDiagnostics` 以 `session.marker` 偵測異常結束；記錄管線與當機診斷於啟動時在背景執行緒初始化，不佔 UI 執行緒。
- **ViewModel 組裝**：頁面 ViewModel 由 `PageViewModelFactory` 建立；短命對話視窗 ViewModel 由擁有者或 `IServerDialogFactory`／`ServerDialogFactory` 建立，持有取消權杖者須 `using`。
- **執行緒與取消**：UI 執行緒不做檔案 I/O；設定於 UI 執行緒擷取快照後以 `Task.Run` 寫檔（防抖透過 `UiDebouncer`，關閉前先寫入）。被 await 者以 `when (ex is not OperationCanceledException)` 讓取消上傳，最上層另記錄取消。命令以 `CanExecute` 防重入，確認對話框後重新檢查狀態。

### 7. 名單管理

`ServerPlayerConfigStore` 讀寫 `ops.json`、`whitelist.json`、`banned-players.json`、`banned-ips.json`，並讀 `usercache.json` 補完名稱與 UUID；讀取可編輯名單檔時區分檔案不存在／0 位元組與鎖檔、權限錯誤或 JSON 損毀（讀取失敗擲 `IOException`，JSON 損毀先備份 `.bad` 再擲 `InvalidDataException`，防止空清單覆寫原檔；唯讀 `usercache.json` 失敗僅記警告回空清單）。

### 8. Java 偵測與 winget

- 過濾 Oracle `javapath` 轉接目錄與 shim。
- `PortableExecutableInspector` 讀 PE 標頭判斷位元數；`JavaVersionParser` 擷取詳細版本（`DetailedVersion`）。
- `java_candidates_cache.json`：檔案未變動且具詳細版本時不重跑 `java -version`；候選根目錄指紋改變才重新列舉；世代編號確保只有最新一輪寫入。
- **winget**：`JavaWingetPackageCatalog` 對應常見 JDK 發行版並以白名單驗證套件識別碼；`JavaWingetOutputParser` 跨語系解析 `winget list`；`JavaWingetInstaller` 負責安裝、更新檢查與 `winget upgrade`；`ProcessRunner` 僅信任 `%LOCALAPPDATA%\Microsoft\WindowsApps\winget.exe`。

### 9. NativeAOT 發布

`scripts/dotnet_publish.ps1` 產出 `output\MinecraftServerManager\` 與同內容的 `output\MinecraftServerManager-win-x64.zip`（不含外層資料夾）。發布設定都在 `App.csproj`，不用第三方加殼。

- **屬性**：`PublishAot`、`TrimMode=full` 不分組態，Debug 也跑同樣的分析器；Release 啟用 Control Flow Guard（`<ControlFlowGuard>Guard</ControlFlowGuard>`）與裁剪開關（`EnableUnsafeUTF7Encoding=false`、`NullabilityInfoContextSupport=false`、`StartupHookSupport=false`、`CustomResourceTypesSupport=false`）；與預設相同的值也明寫，避免預設變動。不啟用 `UseSystemResourceKeys`（否則錯誤訊息只剩資源鍵）。非測試專案設 `IsAotCompatible`。
- **最佳化**：`OptimizationPreference=Size`、`StackTraceSupport=true`；GC `ConserveMemory` 預設 `5`（可透過 MSBuild 屬性 `MsmGcConserveMemory` 覆寫）。
- **AOT 注意事項**：不能用 `Presenter is OverlappedPresenter`（恆為 false），改用 `WindowLayoutHelper.GetOverlappedPresenter`；`ItemsSource` 屬性要宣告成具體陣列；`--smoke-test` 會檢查這些項目。
- **`_UnusedPayload`**：只列不會載入的檔案，升級 Windows App SDK 後須重新確認；另移除 `.pdb`、`.winmd`、`.xaml`。不可移除：`Microsoft.UI.pri`、`Microsoft.WindowsAppRuntime.pri`（檔案選取器與 ColorPicker 資源）、`Microsoft.UI.Xaml.Phone.dll`（`NavigationView` 動態載入）、`Microsoft.ui.xaml.resources.19h1.dll`（以資料檔載入，缺檔即 0xC000027B）、`WinUIEdit.dll`（文字輸入）、`Microsoft.DirectManipulation.dll`（捲動引擎）與 `Microsoft.UI.Xaml.Internal.dll`（由 `Microsoft.ui.xaml.dll` 動態參照）。
- **語系**：只保留 `zh-TW` `.mui`，並於 Release 透過 `PrunePriUnusedLanguages` 將 `MinecraftServerManager.pri` 內 86 種語系裁剪為僅保留 XBF、`en-US` 與 `zh-TW`；其他語系 Windows 的系統控制項文字退回英文。
- **平台限制**：`ModalWindowHost` 關閉的視窗由 WinUI 保留，每次約 2 MB 與 25 個 GDI 物件，空 `Window` 亦同；維持現狀。

### 10. 建置工具鏈

- **原始碼組織**：大型類別拆為 `<類別>.<職責>.cs`；無執行個體狀態的邏輯抽成獨立類別。
- **`scripts/lib/Common.ps1`**：腳本共用函式，腳本與 workflow 不得重複實作。
- **`dotnet_quality_gate.ps1`**：編碼、版本一致性（`CHANGELOG.md`、`docs/index.html` 的版本標記與 JSON-LD `softwareVersion`）、Betterleaks、鎖定還原、格式、Release 建置、測試與涵蓋率（行 ≥ 84.5%、分支 ≥ 77.0%，於 CI 自動輸出 `$GITHUB_STEP_SUMMARY`）。
- **`dotnet_publish.ps1`**：發布、檢查輸出、以 `SmallestSize` 建立 ZIP 並顯示大小與 SHA-256；`-SmokeTest` 解壓縮 ZIP 後跑啟動測試（僅本機）。
- **`extract_release_notes.ps1`**：擷取目前版本 CHANGELOG 章節。
- **測試**：共用替身在 `tests/.../TestSupport`；殼層與時鐘（`TimeProvider`）經建構子注入；非同步呼叫傳 `TestContext.Current.CancellationToken`；命名 `方法_情境_結果`；組合根安全設定由 `CompositionRootConfigurationTests` 驗證。
- **CI**：`ci-test.yml`（含對 `docs/assets/js/**/*.js` 執行 `node --check`，CI 環境將 `NU1902` 視為錯誤阻斷建置）、`codeql.yml`、`oss-scorecard.yml`、`validate-renovate.yml`、`deploy-pages.yml`（`docs/index.html`、`docs/.nojekyll`、`docs/assets/**` 變動時部署 GitHub Pages）、`dependency-submission.yml`（以 `scripts/submit_nuget_dependencies.ps1` 解析各專案 `packages.lock.json` 提交 NuGet 相依圖快照）。
- **發布（`build-release.yml`）**：僅 `master` 手動觸發，由 `release` Environment 保護建置與發布階段，須同 commit 的 CI 與 CodeQL 成功；資產含 `MinecraftServerManager-win-x64.zip`、SLSA 證明、SBOM 與 `.sha256`；先建草稿，驗證後公開。
- **網路**：HTTP 用戶端（`AppCompositionRoot`）啟用 `GZip | Deflate | Brotli` 且停用 Cookie（`UseCookies = false`），重導向管線於發送初始請求前即驗證 `RedirectHostPolicy`；`LogDataMasker` 遮罩 RCON 密碼等敏感鍵值（引號內含空白的值與 `rcon.password=` 整行一併遮罩）。
- **自動更新**：
  - `GitHubReleaseTrustPolicy` 只接受本專案指定標籤（無 Query／Fragment）之 Release HTTPS 資產；`UpdateCheckerService` 只接受非草稿、非預覽且 `immutable: true` 之 Release，只取 ZIP 與其 `.sha256`（沒有就引導手動下載）。
  - `AppUpdateService` 要求版本嚴格大於目前版本，`.sha256` 逐行比對檔名，驗證 SHA-256 與 ZIP 內容；套用時解壓縮到 `update_staging\`，舊檔移到 `update_backup\` 再搬入新檔並啟動，失敗即還原；更新 ZIP 頂層不得含這兩個資料夾名稱；新版啟動後由 `WarmupAsync` 刪除這兩個資料夾，並清除超過 7 天未套用的更新下載檔。
  - 啟動檢查由 `MainViewModel` 直接呼叫 `IUpdateCheckerService`，有新版本才建立「關於與設定」頁處理詢問與套用。
  - 執行檔未簽章，需要時以 `gh attestation verify MinecraftServerManager-win-x64.zip --repo Colin955023/MinecraftServerManager` 手動驗證來源。
- **Renovate**：.NET 與 Windows App SDK 不跨 major，新版滿 3 天才建 PR（安全警報、鎖定檔維護與離線驗證用 Renovate CLI 除外），每週維護鎖定檔、每月 1 日更新 Renovate CLI。

### 11. 共用入口與架構規則（A1～A45）

`SharedEntryArchitectureTests.cs` 以原始碼掃描強制執行下表。標「字串」者連字串內容一併掃描；排除 `bin/`、`obj/` 與自動產生的 `.g.cs`。每條規則附違規樣本驗證；白名單只列實際命中的檔案。新增入口或例外須同步更新本表與測試。路徑省略 `src/MinecraftServerManager.` 前綴。

| 編號 | 規則 | 統一入口／要求 | 允許例外（白名單） |
| --- | --- | --- | --- |
| A1 | 檔案與目錄 I/O | `SafeFileSystem`（含 `GetAvailableFreeSpace`、受限走訪、唯讀屬性清除、`TryDeleteFile`、`ReadTailText`、`IsDirectoryEmpty`、`OpenTextReader`、`OpenReadUnderHandle`、`OpenWriteUnderHandle`）、`AtomicFileWriter`；禁止 `File`、`Directory`、`FileInfo`、`DirectoryInfo`、`FileStream`、`DriveInfo`（含 `IO.`、`System.IO.` 前綴）、`new StreamReader`／`StreamWriter`／`FileSystemWatcher`（含目標型別 `new(`，跨行掃描）、`using static System.IO.` | `SafeFileSystem`（`.cs`、`.TreeEnumerator`、`.IO`、`.FileMutator`、`.PathResolver`、`.HandleWrite`）、`SafeZipArchive.BoundedZipWriter`、`AtomicFileWriter`、`RotatingFileLoggerProvider`、`HttpDownloadClient.Download`（續傳寫入）、`OpenXmlSpreadsheetBuilder`（記憶體 ZIP） |
| A2 | ZIP／JAR | `SafeZipArchive`（逐筆讀取 `ReadEntryBytesBounded`／`ReadEntryTextBounded`）；禁止 `ZipFile`、`new ZipArchive`、`ZipArchiveEntry.Open()`（含 `?.`）、`ExtractToDirectory`／`ExtractToFile`／`CreateEntryFromFile` | `SafeZipArchive`、`SafeZipArchive.BoundedZipWriter`、`OpenXmlSpreadsheetBuilder`（記憶體建立 XLSX） |
| A3 | 外部行程 | `IProcessRunner`、`IExternalLauncher`；禁止 `Process.Start`、`Process.GetProcessById` 等查詢、`new Process`、目標型別 `Process p = new()`、`ProcessStartInfo` | `ProcessRunner`（另實作 `IProcessInspector`；`CrashDiagnostics` 經 `ProcessRunner.QueryStartTimeCore`）、`ShellLauncher`（`IExternalLauncher`） |
| A4 | HTTP 用戶端 | `IHttpPort`；禁止 `new HttpClient`、目標型別 `HttpClient c = new()`、`SocketsHttpHandler`、`HttpClientHandler` | `Presentation/AppCompositionRoot` |
| A5 | JSON | `JsonCodec` + `AppJsonSerializerContext`、`JsonElementReader`；禁止 `JsonSerializer.`、`JsonDocument.`、`JsonNode.Parse`、`new JsonSerializerOptions`（含目標型別 `new(`，跨行掃描）、`.Deserialize<`（`JsonCodec` 除外）、`ReadFromJsonAsync`／`GetFromJsonAsync`，與直接呼叫 `.GetString()`／`.GetInt32()`／`.GetInt64()`／`.GetBoolean()` | `JsonCodec`、`JsonElementReader` |
| A6 | 正規表示式 | `[GeneratedRegex]`；禁止 `new Regex(`、目標型別 `Regex r = new(…)` 與 `Regex` 靜態方法（含跨行寫法） | 無 |
| A7 | UI、對話框、選取器、計時器 | `IDialogService`、`INotificationService`、`IPickerService`、`IProgressService`、`IUiDispatcher`（實作為 `WinUiService`）；選取器以 `FileTypeChoice` 預設集合（Zip／Mrpack／Jar／JavaExecutable／Json／Html／Xlsx／Text，私有建構）限定副檔名；禁止 `MessageBoxW`、`FileOpenPicker`、`FileSavePicker`、`FolderPicker`、`DispatcherTimer`、`DispatcherQueueTimer`、`new ContentDialog`（含目標型別 `new(`，跨行掃描）、`.CreateTimer(`、直接引用 `DispatcherQueue` 型別 | `WinUiService`（`.cs`、`.Pickers`、`.CoalescingProgress`、`.WinUiTimer`）、`MainWindow`（`.xaml.cs`、`.Notifications.cs`）、`TableSortExtensions`（控制項經 `element.DispatcherQueue` 存取不在此限） |
| A8 | unsafe | `src/`、`tests/` 禁止 `unsafe` | 無（自動排除 `obj/`、`bin/`、`.g.cs`） |
| A9 | 分層相依 | Domain 不參照任何專案、不使用 `System.IO`／`System.Net`／`System.Diagnostics`；Core 僅參照 Domain、不使用 `System.IO`／`System.Net.Http`／`System.Diagnostics`（含 `global using` 與完整限定名稱，`System.Diagnostics.CodeAnalysis` 除外）；Domain、Core 不得有 `PackageReference`（白名單為空），且目標框架為 `net10.0`（不含 Windows API）；Infrastructure 不參照 Presentation／App；Presentation 不參照 App 與 WindowsAppSDK；UnitTests 不參照 App | 無 |
| A10 | ViewModel 邊界 | `Presentation/ViewModels` 嚴禁持有原生 `Process` 實體（含 `Process?`、`Process[]`、泛型引數） | 無 |
| A11 | 雜湊 | `HashCalculator`（`TryResolveAlgorithm`、`IsHexDigest`）+ `HashAlgorithmNames`（標準演算法名稱常數）；禁止 `SHA256`、`SHA1`、`MD5`、`SHA512`、`IncrementalHash`、`HashAlgorithm.`、`HashAlgorithmName.`、`CryptographicOperations.HashData` | `HashCalculator`、`HttpDownloadClient.Download`（串流同步計算） |
| A12 | 記錄輸出 | `ComponentLogger`／`AppLogging`；禁止 `Console`（含 `Error`／`Out`）、`Trace`、`Debug`、`Debugger.Log` 直接輸出 | 無 |
| A13 | ViewModel 非同步 | `Presentation/ViewModels` 禁止裸 `_ = XxxAsync(`（含泛型與 `?.`）與 `_ = Task.Run(`，統一使用 `ViewModelBase.RunSafeAsync` | 無 |
| A14 | 系統提示音效 | `AudioFeedback`（`App.OnLaunched` 建立單一執行個體注入 `MainWindow`／`WinUiService`，依 `IsSoundEffectsEnabled` 決定播放）；禁止 `SystemSounds`、`SoundPlayer`、`MessageBeep` | `AudioFeedback` |
| A15 | 日誌等級 | 禁止 `Debug`／`Trace` 等級（`Logger.Debug(`、`_logger.LogDebug(`、`Log(LogLevel.Trace` 等） | 無 |
| A16 | 視窗外觀與強調色 | `WindowChromeService`、`AccentColorService`、`ModalWindowHost`、`WindowIconHelper`；禁止 `AppWindowTitleBar`、`.TitleBar`、`UISettings`、`SetWindowLongPtrW`、`LoadIconW`（`ModalWindowHost` 與 `WindowIconHelper` 係以 `[LibraryImport(EntryPoint = "...")]` 字串宣告，由 A21 管制而非 A16） | `WindowChromeService`、`AccentColorService` |
| A17 | 保留裝置名稱、模組檔名剝除（字串） | `ServerName.IsWindowsDeviceName`（`CON`、`PRN`、`NUL`、`AUX`、`COM1`、`LPT1`、`CLOCK$` 等）、`ModHelpers` | `Domain/ValueObjects/ServerName.cs`、`Core/Mods/ModHelpers.cs` |
| A18 | 例外攔截 | 禁止無型別 `catch` 與未宣告變數且不重新擲出之吞沒型 `catch (Exception)`（含 `when` 篩選，跨行掃描）；一律 `catch (Exception ex)` 或更具體型別 | `RotatingFileLoggerProvider`、`CrashDiagnostics` |
| A19 | 模組副檔名判斷（字串） | `ModHelpers`（`IsJarFileName`、`IsModFileName`、`ToDisabledModFileName` 等） | `ModHelpers`、`Domain/Mods/OnlineModVersion.cs`（相依方向） |
| A20 | Minecraft／PaperMC 版本中繼資料（字串） | `MojangVersionCatalog` 唯一持有版本快取檔名、Mojang Manifest（V2 優先）與 PaperMC 端點 | `MojangVersionCatalog` |
| A21 | P/Invoke | `LibraryImport`／`DllImport`／`static extern` 僅限指定輔助類別 | `App.Diagnostics.cs`、`AudioFeedback`、`ModalWindowHost`、`WindowIconHelper`、`WindowLayoutHelper`、`SafeFileSystem.HandleWrite`、`ProcessRunner.ManagedProcess` |
| A22 | 系統資料夾路徑 | `RuntimePaths`；禁止 `Environment.GetFolderPath`、`Path.GetTempPath` | `RuntimePaths` |
| A23 | 路徑 API | `Path.IsPathFullyQualified`、`Path.TrimEndingDirectorySeparator`、`Path.GetFullPath(path, basePath)`；禁止 `IsPathRooted` 與 `TrimEnd` 分隔字元 | `SafeFileSystem.PathResolver`（`TrySanitizeRelativePath` 拒絕具根路徑項目） |
| A24 | 進度轉接 | 全專案進度轉接、區間換算與節流使用 `SynchronousProgress<T>`、`ProgressMapping`、`ProgressThrottle`；禁止 `new Progress<T>` 與目標型別 `Progress<T> p = new(…)` | 無 |
| A25 | 表格排序 | `TableSortExtensions.SortBy` + `TableSortKeys`（對應 `Func<T, object?>`，容量／下載量採原始數值、不用反射）；欄寬自動調整用 `SortableTableHeader.AutoFit` + `SortKeyMap.WithDisplay`；禁止呼叫端直呼 `SortKeyComparer` | `Presentation/Sorting/SortKeyMap` |
| A26 | 暫存檔命名（字串） | `AtomicFileWriter.CreateTempSiblingPath`／`TempFileExtension` | `AtomicFileWriter` |
| A27 | ANSI 清洗與記憶體參數解析（字串） | `ModHelpers.StripColorAndFormattingCodes`、`MemoryHelpers`（`ApplyMemoryFlags`、`ResolveEffectiveMinMemoryMb`、`CheckServerMemory`、`TryReplaceScriptJvmArgs` 統一記憶體與腳本區段參數處理）；禁止他處以 `[GeneratedRegex]`（含跨行寫法）比對 `\x1B`／`\e`／`-Xmx`（組出啟動參數不在此限） | `Core/Mods/ModHelpers.cs`、`Core/Utilities/MemoryHelpers.cs` |
| A28 | 載入器種類解析 | `LoaderKinds.TryParse`／`ParseOrDefault`；禁止 `Enum.TryParse<LoaderKind>`、`Enum.TryParse(…, out LoaderKind …)`、`Enum.Parse` 與 `typeof(LoaderKind)` 解析 | 無 |
| A29 | 呈現層檔案 I/O | `Presentation/ViewModels`、`App/Views`、`App/Controls` 須經由 `ILocalFileSystem`、`IServerLogReader`、`IModFileService`、`IServersRootService`、`IServerBackupService`（備份摘要、目的地驗證、檔名產生），磁碟 I/O 方法皆為非同步；禁止 `SafeFileSystem.`、`SafeZipArchive.`、`AtomicFileWriter.`、`RuntimePaths.`、`LocalModFileMutator.`、`ModDownloadInstaller.`、`ServersRootRelocator.`、`PropertiesDocumentCodec.`、`StartScriptWriter.`、`ServerTombstoneManager.` | 無 |
| A30 | 視窗尺寸 | `WindowLayoutHelper.ResizeToDip`（邏輯像素依視窗 DPI 換算實體像素）與 `WindowLayoutHelper.GetBounds`；禁止直接呼叫 `AppWindow.Resize`／`ResizeClient` | `WindowLayoutHelper` |
| A31 | 頁面相依集合 | `PageServices` 僅供組合根與頁面工廠；ViewModel 宣告所需的個別相依 | `Presentation/AppCompositionRoot`、`Presentation/ViewModels/PageServices.cs`、`Presentation/ViewModels/PageViewModelFactory.cs` |
| A32 | 視窗材質與標題列 | `WindowChromeService`；禁止直接設定 `SystemBackdrop`、`MicaBackdrop`、`ExtendsContentIntoTitleBar`、`SetTitleBar` | `WindowChromeService` |
| A33 | 有狀態物件建立 | `ServerRegistryStore`、`ServerImportWorkflow`、`ModIndexPersistence`、`ServerRuntime`、`ServerInitializationWorkflow`、`SettingsManager`、`ProcessRunner` 只由組合根或專屬擁有者建立（含命名空間前綴與目標型別 `X x = new()` 寫法） | `App.xaml.cs`、`Presentation/ViewModels/PageViewModelFactory`、`ServerManager`、`ServerRuntimeHost`、`LocalModScanner` |
| A34 | XAML 色彩與字級 | 使用主題資源與字階 token；禁止色碼（含 3／4 位短碼）與數值 `FontSize`（含 `Setter`） | `App.xaml` |
| A35 | 圖示（字串） | 使用 `Resources/Glyphs.xaml` 與 `SymbolThemeFontFamily`；全專案原始碼（Domain／Core／Infrastructure／Presentation／App）與 XAML 禁止 emoji（文字箭頭 `➔` 除外），且全 `src/` 禁止寫死 Segoe 字型（`<FontIcon>` 須顯式指定 `SymbolThemeFontFamily`，由 `GlyphsResourceTests.cs` 把關） | 無 |
| A36 | 載入器檔案配置字串（字串） | 標準檔名由 `ServerDefaults` 常數（`ServerJarFileName`、`RunBatFileName`、`WinArgsFileName`、`LatestLogFileName`、`CrashReportsDirectoryName` 等）提供；禁止他處寫入字面值 `"server.jar"`、`"win_args.txt"`、`"run.bat"`、`"latest.log"`、`"crash-reports"` | `ServerDefaults` |
| A37 | 載入器名稱比較（字串） | Core／Infrastructure 禁以 `Equals`、`StartsWith`、`EndsWith`、`==`、`!=`、`case`、`is` 比對 `"fabric"`、`"forge"`、`"neoforge"`、`"quilt"`、`"paper"`；改用 `LoaderKind`、`LoaderKinds.TryParseModrinthId`、`LoaderLayout` | `ServerInspector`（啟動 JAR 檔名前綴偵測，非載入器判斷） |
| A38 | 暫時性 I/O 重試 | `src/` 全面禁止 `Thread.Sleep(`，暫時性 I/O 重試統一使用 `SafeFileSystem.RetryOnTransientIo` | `SafeFileSystem.FileMutator`（`RetryOnTransientIo` 本體） |
| A39 | 單飛快取 | Infrastructure 禁止 `Lazy<Task<…>>`；統一使用 `SingleFlight<TKey, TValue>` | `SingleFlight` |
| A40 | 對話框關閉繫結 | `App/Views` 禁止直接 `.RequestClose +=`／`-=`；統一使用 `ModalWindowHost.AttachDialog` | 無 |
| A41 | 外部開啟 | `Presentation/ViewModels` 禁止直呼 `IExternalLauncher.OpenUrl／OpenFolder／OpenFile／ShowInFolder`；統一使用 `UiServiceExtensions` 的 `*OrWarn` 方法 | 無 |
| A42 | 測試衛生 | tests 禁止 `Thread.Sleep(`、無 handler 的 `new HttpClient()`、`Process.Start(` | `TempDirectory`（清除時等待檔案釋放）、`TestJunction`（建立 junction 需啟動 cmd.exe） |
| A43 | 空 catch | 禁止空 `catch` 區塊（含僅註解者），掃描範圍涵蓋 `src/` 與 `tests/`；至少須記錄或重新擲出 | `RotatingFileLoggerProvider`、`CrashDiagnostics`（日誌器自身失敗無回報管道） |
| A44 | OperationCanceledException | `catch (OperationCanceledException)`／`TaskCanceledException` 區塊內須 `throw`、記錄（`Logger`／`ComponentLogger`／`AppLogging`）或經 UI 通知（`_ui.`／`ui.`／`.Notify(`／`.ShowErrorAsync(`／`.ShowWarningAsync(`／`.ShowInfoAsync(`），禁止無聲結束；設計規範另要求非呼叫端取消之逾時須重試或回傳失敗並記錄（`when` 排除呼叫端取消） | `WinUiService`（取消經 `TrySetCanceled` 傳回等待端） |
| A45 | XAML 繫結 | App 專案之 XAML 禁止 `{Binding}`，使用 `{x:Bind}` | 無 |

共用入口登記（新增時同步更新）：

- Domain：`LoaderLayout`（載入器檔案配置）、`ServerDefaults`（標準檔名）、`LoaderKinds`（解析與 Modrinth 識別字對映）、`NumericSegmentComparer`（含 `CompareTrimmingLeadingZeros` 版本比較）。
- Core：`LoaderCompatibility`（載入器相容性）、`RedirectHostPolicy`（重新導向主機白名單）、`ServerUpgradePolicy`（同載入器升級規則）、`MemoryHelpers`（含 `NormalizeOptionalMinMemoryMb` 夾限輔助）。
- Infrastructure：`SafeFileSystem.RetryOnTransientIo`（I/O 重試，支援線性與指數退避）、`SafeFileSystem.OpenWriteUnderHandle`／`OpenReadUnderHandle`（控制代碼安全讀寫，採 `ArrayPool` 緩衝池化與預先配置）、`VerifiedDownloadHelper`（受信任來源與重導向白名單驗證下載共用管線）、`ProcessOutputCapture`（短命行程輸出收集，含字元上限）、`PaperPluginYamlReader`（Paper 外掛 YAML 解析）、`SingleFlight<TKey, TValue>`（同鍵共用結果）、`ServerLaunchPlanner.BuildJvmAndTargetArgs`（啟動參數）、`ServerSetupHelpers`（`InitializeDefaultConfigFiles`、`CreateMonotonicLoaderProgress`）與 `EphemeralStagingScope`（暫存提交與回復）、`HostRateLimitPacer`（回應標頭限流協調）。
- Presentation：`DialogViewModelBase`、`IDialogCloseRequester`、`IUnsavedChangesPrompt`、`PageKeys`（頁面鍵）、`ProcessControlExceptions.IsExpected`（行程控制預期例外）、`UiServiceExtensions.*OrWarn`／`EnsureDirectoryAndOpenFolderOrWarnAsync`（外部開啟與資料夾建立共用）、`UiDebouncer`（單次 UI 防彈跳計時器）、`JavaResolutionHelper.FindByExecutablePathAsync`、`CollectionSortController`、`AccentColorMath`、`WindowLayoutMath`、`TablePresentationMath`。
- App 對話框與控制項：`ModalWindowHost.AttachDialog`、`INestableContentDialog`、`ListViewBehaviors`、`VisualTreeHelperExtensions`、`BusyStatusIndicator`、`StatusInfoBar`、`DialogFooterBar`；`ThemeBrush`（載入與主題變更時重套筆刷）；`InfoBarThemeRefresh`（InfoBar 背景隨主題更新，所有 InfoBar 須設定）；`WheelPassthroughComboBox`（收合時滾輪捲動頁面而非切換選項，所有下拉選單須使用）。
