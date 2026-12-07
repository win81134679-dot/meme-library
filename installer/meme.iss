; 梗圖庫 Windows 安裝程式（Inno Setup 6.1+）
; 由 tools\build-installer.ps1 編譯：ISCC /DAppVersion=x.y.z meme.iss
; 取捨與限制在 docs\安裝程式.md。捷徑、右鍵選單、開機自啟、防火牆規則、通知識別全部由安裝程式做，
; 程式本身一件都不做：未簽章的 exe 自己建捷徑或寫 Run 機碼會被這台的防毒當成可疑行為。

#define AppName "梗圖庫"
#define ExeName "meme-gui.exe"
#define CliName "meme.exe"
; 第一次發佈後不能再改：升級與解除安裝靠它找到舊的安裝
#define AppId "{{6E037E88-8652-47E1-9469-30F8A7CE8964}"
; 第一次發佈後不能再改，而且要跟 meme-gui 的單一實例 mutex 同一個字串
#define MutexName "meme-gui-single-instance"
#define FirewallRule "梗圖庫同步（TCP 45790）"
; 通知（toast）的來源識別；要跟 meme-gui 發通知用的 AUMID 同一個字串，也是 Android 的 applicationId
#define Aumid "app.memelib"
; 跟 tools\安裝右鍵選單.ps1 的開發版寫在同一個子樹
#define VerbKey "Software\Classes\SystemFileAssociations\image\shell\MemeLibAdd"

#ifndef AppVersion
  #error 請用 tools\build-installer.ps1 編譯（要傳 /DAppVersion=...）
#endif
#ifndef ReleaseDir
  #define ReleaseDir "..\desktop\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "..\out\installer"
#endif

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=梗圖庫
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} 安裝程式
; 不需要系統管理員：預設裝到 %LOCALAPPDATA%\Programs\梗圖庫、登錄檔寫 HKCU。
; 只有明確帶 /ALLUSERS 才升成系統管理員，這時才有權限加防火牆規則。
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={autopf}\{#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-Setup-v{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#ExeName}
UninstallDisplayName={#AppName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; 程式開著時不硬關：硬關會留下寫到一半的 .part，請使用者自己從系統匣結束
AppMutex={#MutexName}
CloseApplications=no

[Languages]
Name: "cht"; MessagesFile: "ChineseTraditional.isl"

[Messages]
cht.SetupAppRunningError={#AppName} 正在執行。%n%n請先在系統匣圖示按右鍵選「結束」，再按「確定」繼續；按「取消」離開安裝。
cht.UninstallAppRunningError={#AppName} 正在執行。%n%n請先在系統匣圖示按右鍵選「結束」，再按「確定」繼續；按「取消」離開。

[Tasks]
Name: "desktopicon"; Description: "在桌面建立「{#AppName}」捷徑"; GroupDescription: "捷徑："; Flags: unchecked
Name: "contextmenu"; Description: "檔案總管右鍵加入「加入梗圖庫」（圖片檔，可多選）"; GroupDescription: "整合："
Name: "autostart"; Description: "登入 Windows 時自動啟動（縮在系統匣，隨時可用快捷鍵貼圖）"; GroupDescription: "整合："; Flags: unchecked

[Files]
Source: "{#ReleaseDir}\{#ExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\{#CliName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\tools\meme-add-hidden.vbs"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
; 通知左上角的圖示（下面 AppUserModelId 的 IconUri 指到它）
Source: "..\assets\icon-256.png"; DestDir: "{app}"; DestName: "icon.png"; Flags: ignoreversion
; 編輯器的字型（全部 SIL OFL，授權在 docs\legal\字型授權.md）；程式用 Renderer::with_fonts_dir({app}\fonts) 讀
Source: "..\assets\fonts\*"; DestDir: "{app}\fonts"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#ExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#ExeName}"; WorkingDir: "{app}"; Tasks: desktopicon
; 開機自啟是 Startup 資料夾裡的捷徑，由安裝程式建、解除安裝時一起刪；程式自己不建
Name: "{userstartup}\{#AppName}"; Filename: "{app}\{#ExeName}"; Parameters: "--tray"; WorkingDir: "{app}"; Tasks: autostart

[Registry]
; 右鍵選單：meme.exe 是主控台程式，直接叫會閃黑窗，所以墊 wscript（GUI 子系統）的 shim；
; 不帶 --library，庫資料夾由 meme add 讀 settings.json。多選時 Windows 逐檔叫起一個行程，靠 sha256 去重。
Root: HKA; Subkey: "{#VerbKey}"; ValueType: string; ValueName: ""; ValueData: "加入梗圖庫"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKA; Subkey: "{#VerbKey}"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#ExeName}"",0"; Tasks: contextmenu
Root: HKA; Subkey: "{#VerbKey}"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: contextmenu
Root: HKA; Subkey: "{#VerbKey}\command"; ValueType: string; ValueName: ""; ValueData: """{sys}\wscript.exe"" ""{app}\meme-add-hidden.vbs"" ""{app}\{#CliName}"" ""%1"""; Tasks: contextmenu
; 通知：Windows 靠這個機碼認得通知是誰發的；沒有它 toast 會靜默不顯示。寫目前使用者，程式本身只讀不寫。
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Aumid}"; ValueType: string; ValueName: "DisplayName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Aumid}"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\icon.png"

[Run]
; 防火牆規則要系統管理員；預設的一般權限安裝不做，第一次開同步時 Windows 會問一次（私人網路按「允許」）。
; 先刪同名舊規則再加，升級時不會累積；刪不到（第一次裝）回非 0 是正常的。
Filename: "netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#FirewallRule}"""; Flags: runhidden waituntilterminated; Check: IsAdminInstallMode; StatusMsg: "設定 Windows 防火牆…"
Filename: "netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#FirewallRule}"" dir=in action=allow protocol=TCP localport=45790 remoteip=localsubnet profile=private,public enable=yes"; Flags: runhidden waituntilterminated; Check: IsAdminInstallMode
; 用一般權限啟動，不然拖放與剪貼簿會被 UAC 隔離
Filename: "{app}\{#ExeName}"; Description: "立即啟動 {#AppName}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#FirewallRule}"""; Flags: runhidden waituntilterminated; Check: IsAdminInstallMode; RunOnceId: "fw-sync"

[Code]
// 庫資料夾（預設 文件\梗圖庫）是使用者的梗圖，任何情況都不刪。
// 設定檔在 %APPDATA%\梗圖庫（裝置 id、庫位置、同步設定）；預設留著，問過才刪。
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  dataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    dataDir := ExpandConstant('{userappdata}\{#AppName}');
    if DirExists(dataDir) then
      if MsgBox('要一併刪除設定檔嗎？（裝置 id、庫位置、同步設定）' + #13#10 + dataDir + #13#10#13#10 +
                '你的梗圖庫資料夾不會被刪。', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(dataDir, True, True, True);
  end;
end;
