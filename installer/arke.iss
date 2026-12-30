; Flutto's installer (Inno Setup 6.7.4 or later; 6.6 brought dark mode).
;
;   iscc /DAppVersion=0.4.0 /DArch=x64 /DSourceExe=..\dist\arke-0.4.0.exe /O..\dist installer\arke.iss
;
; `cargo xtask build` runs this when Inno Setup is installed. It installs for the current user by
; default (%LOCALAPPDATA%\Programs\Arke, no administrator approval); the first dialog also offers
; "all users" (Program Files). Besides the files it only writes the uninstall entry Windows lists
; under Settings > Apps, and for all users Arke's COM class (see [Registry]).
;
; Arke's own updater runs a newer setup with /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
; /NOREDIRECTIONGUARD, and /LAUNCH to start Arke again when it is done (with /BACKGROUND: in the
; background, no window). Without /LAUNCH (Arke was quit) nothing starts; the next start is the new
; version.
;
; RedirectionGuard (#406): Inno Setup 6.7.0 and later turn on this Windows mitigation for Setup,
; and a process with it can't follow junctions a standard user made (Scoop's `current`: os error
; 448). 6.7.0 to 6.7.3 pass it on to the Arke started by [Run], and so does 6.7.4 when Setup didn't
; have to ask for elevation, as in a per-user install; Arke then starts itself again through the
; desktop shell (crates/app/src/platform/windows/redirection_guard.rs). An update is per-user and
; silent, so the updater turns the mitigation off for it (/NOREDIRECTIONGUARD); an install started
; by hand keeps it.
; Uninstalling runs `arke.exe --uninstall --quiet` first, which undoes what Arke changed itself
; (the search service, "Open folders in Arke", saved passwords, its data folders). Settings are
; kept or removed as asked; /KEEPSETTINGS or /REMOVESETTINGS answer for the in-app "Remove Arke".
;
; Check flutto.exe.new before replacing flutto.exe. Keep the old name live while preparing
; a backup: a killed installer cannot run DeinitializeSetup to repair a missing shell target.
; Publish with one same-directory rename, never a delete followed by a rename.
; When an update fails, start the old version. Until the name flutto.exe is available again,
; folders go back to File Explorer and Flutto can run from flutto.exe.kept. Setup's log is kept as
; setup-failed.log beside Arke's own log, and the download's signature is renamed to .failed: no
; Arke runs a download without its signature, and one that knows the mark doesn't put that version
; in by itself again (crates/app/src/update.rs, `failed_setups`).

; 6.7.0 to 6.7.3 pass RedirectionGuard on to the programs [Run] starts (see above).
#if Ver < EncodeVer(6,7,4)
  #error Inno Setup 6.7.4 or later is needed (6.7.0 to 6.7.3 pass RedirectionGuard on to Flutto, #406)
#endif

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
; Previews only: /DWizardMode=light or dark; releases follow Windows (dynamic).
#ifndef WizardMode
  #define WizardMode "dynamic"
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to flutto.exe>
#endif
#if Arch == "arm64"
  #define ArchSuffix "-arm64"
  #define ArchAllowed "arm64"
#else
  #define ArchSuffix ""
  #define ArchAllowed "x64compatible"
#endif

[Setup]
AppId={{6BAEF36B-0B5D-46A4-A37A-624A185D4B81}
AppName=Flutto Filer
AppVersion={#AppVersion}
AppVerName=Flutto Filer {#AppVersion}
AppPublisher=Flutto and Arke contributors
#ifdef FluttoRepository
AppPublisherURL=https://github.com/{#FluttoRepository}
AppSupportURL=https://github.com/{#FluttoRepository}/issues
AppUpdatesURL=https://github.com/{#FluttoRepository}/releases
#endif
#ifdef FluttoAuthenticode
SignTool=FluttoSign
SignedUninstaller=yes
#endif
VersionInfoVersion={#Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)}
VersionInfoProductName=Flutto Filer
AppCopyright=Copyright (C) 2026 Koimsurai and Flutto contributors
VersionInfoDescription=Flutto Filer setup
DefaultDirName={autopf}\Flutto
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#ArchAllowed}
MinVersion=10.0.17763
OutputBaseFilename=flutto-{#AppVersion}{#ArchSuffix}-setup
SetupIconFile=..\crates\app\assets\brand\flutto\Flutto.ico
UninstallDisplayIcon={app}\flutto.exe
UninstallDisplayName=Flutto Filer
WizardStyle=modern {#WizardMode}
WizardSizePercent=100
WizardImageFile=flutto-wizard-100.bmp,flutto-wizard-125.bmp,flutto-wizard-150.bmp,flutto-wizard-175.bmp,flutto-wizard-200.bmp
WizardSmallImageFile=flutto-wizard-small-100.bmp,flutto-wizard-small-125.bmp,flutto-wizard-small-150.bmp,flutto-wizard-small-175.bmp,flutto-wizard-small-200.bmp
; Dynamic mode takes separate images for dark; the transparent ones work on both backgrounds.
WizardImageFileDynamicDark=flutto-wizard-100.bmp,flutto-wizard-125.bmp,flutto-wizard-150.bmp,flutto-wizard-175.bmp,flutto-wizard-200.bmp
WizardSmallImageFileDynamicDark=flutto-wizard-small-100.bmp,flutto-wizard-small-125.bmp,flutto-wizard-small-150.bmp,flutto-wizard-small-175.bmp,flutto-wizard-small-200.bmp
WizardImageAlphaFormat=defined
WizardImageStretch=no
WizardImageBackColor=$fbfbfb
WizardImageBackColorDynamicDark=$272727
Compression=lzma2/max
SolidCompression=yes
; Arke is asked to quit first (PrepareToInstall). Nothing else is closed: see above.
CloseApplications=no
RestartApplications=no
; A log in the temp folder every time: an update runs unseen, and its log says why it failed.
SetupLogging=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "zhtw"; MessagesFile: "Languages\ChineseTraditional.isl"
Name: "zhcn"; MessagesFile: "Languages\ChineseSimplified.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "th"; MessagesFile: "compiler:Languages\Thai.isl"
Name: "vi"; MessagesFile: "Languages\Vietnamese.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[Messages]
en.SelectTasksLabel2=Choose additional tasks for [name], then click Install.
ja.SelectTasksLabel2=[name] の追加タスクを選び、「インストール」をクリックしてください。
zhtw.SelectTasksLabel2=選擇 [name] 的附加工作，然後按一下「安裝」。
zhcn.SelectTasksLabel2=选择 [name] 的附加任务，然后单击“安装”。
de.SelectTasksLabel2=Wählen Sie zusätzliche Aufgaben für [name] und klicken Sie auf „Installieren“.
es.SelectTasksLabel2=Elige las tareas adicionales de [name] y pulsa Instalar.
ptbr.SelectTasksLabel2=Escolha tarefas adicionais para [name] e clique em Instalar.
ru.SelectTasksLabel2=Выберите дополнительные задачи для [name] и нажмите «Установить».
fr.SelectTasksLabel2=Choisissez les tâches supplémentaires pour [name], puis cliquez sur Installer.
ko.SelectTasksLabel2=[name]의 추가 작업을 선택한 후 설치를 클릭하세요.
th.SelectTasksLabel2=เลือกงานเพิ่มเติมสำหรับ [name] แล้วคลิกติดตั้ง
vi.SelectTasksLabel2=Chọn tác vụ bổ sung cho [name] rồi bấm Cài đặt.
it.SelectTasksLabel2=Scegli le attività aggiuntive per [name] e fai clic su Installa.
pl.SelectTasksLabel2=Wybierz dodatkowe zadania dla [name] i kliknij Zainstaluj.
uk.SelectTasksLabel2=Виберіть додаткові завдання для [name] і натисніть «Встановити».

#if Arch == "arm64"
en.WindowsVersionNotSupported=This is the ARM64 version of Flutto. For this PC, download flutto-setup.exe from the same page.
ja.WindowsVersionNotSupported=これは Flutto の ARM64 版です。この PC には同じページの flutto-setup.exe をダウンロードしてください。
zhtw.WindowsVersionNotSupported=這是 Flutto 的 ARM64 版本。請在同一頁面為此電腦下載 flutto-setup.exe。
zhcn.WindowsVersionNotSupported=这是 Flutto 的 ARM64 版本。请在同一页面为此电脑下载 flutto-setup.exe。
de.WindowsVersionNotSupported=Dies ist Flutto für ARM64. Laden Sie für diesen PC flutto-setup.exe von derselben Seite herunter.
es.WindowsVersionNotSupported=Esta versión de Flutto es para ARM64. Descarga flutto-setup.exe en la misma página para este equipo.
ptbr.WindowsVersionNotSupported=Esta é a versão ARM64 do Flutto. Para este computador, baixe flutto-setup.exe na mesma página.
ru.WindowsVersionNotSupported=Это версия Flutto для ARM64. Для этого ПК скачайте flutto-setup.exe с той же страницы.
fr.WindowsVersionNotSupported=Cette version d’Flutto est pour ARM64. Pour ce PC, téléchargez flutto-setup.exe sur la même page.
ko.WindowsVersionNotSupported=Flutto ARM64 버전입니다. 이 PC에는 같은 페이지에서 flutto-setup.exe를 다운로드하세요.
th.WindowsVersionNotSupported=นี่คือ Flutto รุ่น ARM64 สำหรับพีซีนี้ให้ดาวน์โหลด flutto-setup.exe จากหน้าเดียวกัน
vi.WindowsVersionNotSupported=Đây là bản ARM64 của Flutto. Với máy này, hãy tải flutto-setup.exe từ cùng trang.
it.WindowsVersionNotSupported=Questa è la versione ARM64 di Flutto. Per questo PC scarica flutto-setup.exe dalla stessa pagina.
pl.WindowsVersionNotSupported=To wersja Flutto dla ARM64. Dla tego komputera pobierz flutto-setup.exe z tej samej strony.
uk.WindowsVersionNotSupported=Це версія Flutto для ARM64. Для цього ПК завантажте flutto-setup.exe з тієї ж сторінки.
#endif

[CustomMessages]
en.PortableFolder=Choose a separate folder. This location contains a portable copy or Arke.
zhtw.PortableFolder=請選擇其他資料夾。此處已有可攜版或 Arke。
zhcn.PortableFolder=请选择其他文件夹。此处已有便携版或 Arke。
de.PortableFolder=Bitte einen anderen Ordner auswählen. Hier befindet sich eine portable Version oder Arke.
es.PortableFolder=Elige otra carpeta. Esta contiene una versión portátil o Arke.
ptbr.PortableFolder=Escolha outra pasta. Esta contém uma versão portátil ou o Arke.
ja.PortableFolder=ポータブル版または Arke があるため、別のフォルダーを選んでください。
ru.PortableFolder=Выберите другую папку. Здесь находится переносная версия или Arke.
fr.PortableFolder=Choisissez un autre dossier. Celui-ci contient une version portable ou Arke.
ko.PortableFolder=다른 폴더를 선택하세요. 이 폴더에는 포터블 버전 또는 Arke가 있습니다.
th.PortableFolder=เลือกโฟลเดอร์อื่น ที่นี่มีรุ่นพกพาหรือ Arke อยู่แล้ว
vi.PortableFolder=Chọn thư mục khác. Thư mục này chứa bản di động hoặc Arke.
it.PortableFolder=Scegli un’altra cartella. Questa contiene una versione portatile o Arke.
pl.PortableFolder=Wybierz inny folder. Tutaj znajduje się wersja przenośna lub Arke.
uk.PortableFolder=Виберіть іншу теку. Тут є переносна версія або Arke.
en.ArkeNotice=Arke is installed. Enable Windows integration in only one app.
ja.ArkeNotice=Arke を検出しました。Windows 統合は片方だけで有効にしてください。
zhtw.ArkeNotice=已安裝 Arke。為避免衝突，請只在其中一個應用程式啟用 Windows 整合。
zhcn.ArkeNotice=已安装 Arke。为避免冲突，请只在一个应用中启用 Windows 集成。
de.ArkeNotice=Arke ist installiert. Aktivieren Sie die Windows-Integration nur in einer App, um Konflikte zu vermeiden.
es.ArkeNotice=Arke está instalado. Para evitar conflictos, activa la integración con Windows en una sola aplicación.
ptbr.ArkeNotice=O Arke está instalado. Para evitar conflitos, ative a integração com o Windows em apenas um aplicativo.
ru.ArkeNotice=Arke уже установлен. Во избежание конфликтов включите интеграцию с Windows только в одном приложении.
fr.ArkeNotice=Arke est installé. Pour éviter les conflits, activez l’intégration à Windows dans une seule application.
ko.ArkeNotice=Arke가 설치되어 있습니다. 충돌을 방지하려면 한 앱에서만 Windows 통합을 켜세요.
th.ArkeNotice=ติดตั้ง Arke อยู่แล้ว เพื่อป้องกันปัญหา ให้เปิดการทำงานร่วมกับ Windows ในแอปเดียวเท่านั้น
vi.ArkeNotice=Arke đã được cài đặt. Để tránh xung đột, chỉ bật tích hợp Windows trong một ứng dụng.
it.ArkeNotice=Arke è installato. Per evitare conflitti, attiva l’integrazione con Windows in una sola app.
pl.ArkeNotice=Program Arke jest zainstalowany. Aby uniknąć konfliktów, włącz integrację z systemem Windows tylko w jednej aplikacji.
uk.ArkeNotice=Arke вже встановлено. Щоб уникнути конфліктів, увімкніть інтеграцію з Windows лише в одній програмі.

en.KeepSettings=Keep your Flutto settings, pinned folders and workspaces for next time?
ja.KeepSettings=次回のために Flutto の設定、ピン留めしたフォルダ、ワークスペースを残しますか？
zhtw.KeepSettings=保留 Flutto 設定、固定的資料夾和工作區以供下次使用？
zhcn.KeepSettings=保留 Flutto 设置、固定的文件夹和工作区以供下次使用？
de.KeepSettings=Flutto-Einstellungen, angeheftete Ordner und Arbeitsbereiche für später behalten?
es.KeepSettings=¿Conservar los ajustes de Flutto, las carpetas fijadas y los espacios de trabajo para la próxima vez?
ptbr.KeepSettings=Manter as configurações do Flutto, pastas fixadas e espaços de trabalho para a próxima vez?
ru.KeepSettings=Сохранить настройки Flutto, закреплённые папки и рабочие области на будущее?
fr.KeepSettings=Conserver les paramètres d’Flutto, dossiers épinglés et espaces de travail pour la prochaine fois ?
ko.KeepSettings=다음에 사용할 수 있도록 Flutto 설정, 고정 폴더 및 작업 영역을 유지할까요?
th.KeepSettings=เก็บการตั้งค่า Flutto โฟลเดอร์ที่ปักหมุด และพื้นที่ทำงานไว้ใช้ครั้งหน้าหรือไม่
vi.KeepSettings=Giữ cài đặt Flutto, thư mục đã ghim và không gian làm việc cho lần sau?
it.KeepSettings=Conservare impostazioni di Flutto, cartelle fissate e aree di lavoro per la prossima volta?
pl.KeepSettings=Zachować ustawienia Flutto, przypięte foldery i obszary robocze na przyszłość?
uk.KeepSettings=Зберегти налаштування Flutto, закріплені папки й робочі області на майбутнє?

[Tasks]
; Shortcuts are made on a first install only (`Updating`, #1712): Setup would otherwise tick this
; again as the last install left it and bring back a shortcut the user deleted or moved.
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "flutto.exe.new"; Flags: ignoreversion; AfterInstall: PutNewIn

[UninstallDelete]
; Setup only knows arke.exe.new.
Type: files; Name: "{app}\flutto.exe"
Type: files; Name: "{app}\flutto.exe.kept*"

[Icons]
; The installed copy's AppUserModelID (`crates/platform/src/windows/app_id.rs`): pinned from
; these, Arke shares the taskbar button of its windows (#589).
; An update makes none (`Updating`): one the user deleted stays deleted, one they moved stays where
; it is, and one that is there isn't touched (it points at the same arke.exe).
Name: "{autoprograms}\Flutto"; Filename: "{app}\flutto.exe"; AppUserModelID: "Flutto.FileManager"; Check: IsFirstInstall
Name: "{autodesktop}\Flutto"; Filename: "{app}\flutto.exe"; AppUserModelID: "Flutto.FileManager"; Tasks: desktopicon; Check: IsFirstInstall

[Registry]
; All users only (#451): "Open folders in Arke" points folders at Arke's COM class from HKCU, but a
; program running as administrator doesn't read per-user COM classes, so it got "Class not
; registered". The class in HKLM lets it reach Arke; RunAs "Interactive User" makes COM start
; arke.exe as the signed-in user, never as administrator. On its own (the setting off) nothing uses
; it. Uninstalling deletes both keys.
Root: HKLM; Subkey: "Software\Classes\CLSID\{{E9C972AD-AD36-47CB-9570-72C735C74F5B}"; ValueType: string; ValueName: ""; ValueData: "Flutto"; Flags: uninsdeletekey; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\CLSID\{{E9C972AD-AD36-47CB-9570-72C735C74F5B}"; ValueType: string; ValueName: "AppID"; ValueData: "{{E9C972AD-AD36-47CB-9570-72C735C74F5B}"; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\CLSID\{{E9C972AD-AD36-47CB-9570-72C735C74F5B}\LocalServer32"; ValueType: string; ValueName: ""; ValueData: """{app}\flutto.exe"""; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\AppID\{{E9C972AD-AD36-47CB-9570-72C735C74F5B}"; ValueType: string; ValueName: "RunAs"; ValueData: "Interactive User"; Flags: uninsdeletekey; Check: IsAdminInstallMode

[Run]
; Each Arke started here says so (`--from-setup`, and 0 in `--after-update 0`): it starts itself
; again through the desktop shell, or the programs it opens stay tied to Setup (#414).
Filename: "{app}\flutto.exe"; Parameters: "--from-setup"; Description: "{cm:LaunchProgram,Flutto}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; After an update Arke reopens the tabs that were open (`--after-update`; 0: the old process is
; already gone, there is nothing to wait for).
Filename: "{app}\flutto.exe"; Parameters: "--after-update 0"; Check: LaunchAfterUpdate; Flags: nowait runasoriginaluser
; Updated while Arke ran in the background with no window open: back in the background.
Filename: "{app}\flutto.exe"; Parameters: "--from-setup --background"; Check: LaunchInBackground; Flags: nowait runasoriginaluser

[Code]
const
  ArkeKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{3593FF9D-559F-4CAF-98F5-21A310C846D4}_is1';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6BAEF36B-0B5D-46A4-A37A-624A185D4B81}_is1';
  { Setup's exit code when the old version is back although the files went in. }
  ExitPutBack = 100;
  MoveReplaceExisting = 1;
  MoveWriteThrough = 8;

var
  KeepSettings: Boolean;
  { The program file, the name the old one gets, and the version Windows lists for it. }
  Exe, Kept, KeptVersion: String;
  { The new program file is in place and starts. }
  Installed: Boolean;
  { This setup made a backup or found an existing installation at this exact location. }
  SavedOld, PreviousHere: Boolean;
  { [Run] starts whatever flutto.exe is there, the old one too. }
  StartedByRun: Boolean;
  { An Flutto of this install mode is there already (set before anything is installed: Setup writes
    its own entry at the end). }
  Updating, NoticeShown: Boolean;

function MoveFileEx(Source, Target: String; Flags: Cardinal): Boolean;
  external 'MoveFileExW@kernel32.dll stdcall';
function LinkBackup(Backup, Existing: String; Reserved: LongWord): Boolean;
  external 'CreateHardLinkW@kernel32.dll stdcall';

function HasParam(Name: String): Boolean;
begin
  Result := Pos(Uppercase(Name), Uppercase(GetCmdTail)) > 0;
end;

{ For [Icons]: a Check names a function. }
function IsFirstInstall: Boolean;
begin
  Result := not Updating;
end;

{ An update has nothing to ask on the tasks page: its only task is a shortcut, and an update makes
  none. The page would offer the box ticked as the last install left it (#1712). }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and RegKeyExists(HKA, UninstallKey);
end;

{ Flutto's updater passes /LAUNCH so the new version starts when the silent update is done. }
function LaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and HasParam('/LAUNCH') and not HasParam('/BACKGROUND');
end;

{ /LAUNCH /BACKGROUND: Flutto ran in the background with no window, and goes back to that. }
function LaunchInBackground: Boolean;
begin
  Result := WizardSilent and HasParam('/LAUNCH') and HasParam('/BACKGROUND');
end;

{ Without the Ready page, the page before it starts the install: say so on its button. }
procedure CurPageChanged(CurPageID: Integer);
var
  Delta: Integer;
begin
  if CurPageID <> wpSelectTasks then
    Exit;
  WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  if WizardSilent or NoticeShown or not (RegKeyExists(HKCU, ArkeKey) or RegKeyExists(HKLM, ArkeKey)) then
    Exit;
  NoticeShown := True;
  with WizardForm.SelectTasksLabel do
    Caption := Caption + #13#10#13#10 + CustomMessage('ArkeNotice');
  Delta := WizardForm.AdjustLabelHeight(WizardForm.SelectTasksLabel);
  WizardForm.TasksList.Top := WizardForm.TasksList.Top + Delta;
  WizardForm.TasksList.Height := WizardForm.TasksList.Height - Delta;
end;

{ Renames a file, trying for up to 10 s: security software may have it open for a moment. }
function RenamePatiently(From, Target: String; ReplaceExisting: Boolean): Boolean;
var
  I: Integer;
  Error: Cardinal;
begin
  Error := 0;
  for I := 1 to 20 do
  begin
    if ReplaceExisting then
      Result := MoveFileEx(From, Target, MoveReplaceExisting or MoveWriteThrough)
    else
      Result := MoveFileEx(From, Target, 0);
    if Result then
      Break;
    Error := DLLGetLastError;
    Sleep(500);
  end;
  Log(Format('%s to %s: %d', [ExtractFileName(From), ExtractFileName(Target), Ord(Result)]));
  if Error <> 0 then
    Log(Format('  refused with error %d, %s', [Error, SysErrorMessage(Error)]));
end;

{ Only for an absent target. If the source is open without delete sharing, a copy
  may still work. Neither attempt may overwrite a newer version that arrived meanwhile. }
function BecomeExe(From: String): Boolean;
begin
  Result := RenamePatiently(From, Exe, False);
  if Result then
    Exit;
  Result := CopyFile(From, Exe, True);
  Log(Format('%s copied to flutto.exe: %d', [ExtractFileName(From), Ord(Result)]));
  if Result then
    DeleteFile(From);
end;

{ A leftover in an arbitrary install directory is not an old version to launch. }
function HasBackup: Boolean;
begin
  Result := (SavedOld or PreviousHere) and FileExists(Kept);
end;

{ Frees the name flutto.exe.kept. What an update before left there is deleted, or moved aside while
  something still runs from it; the next Flutto that starts deletes those too
  (crates/app/src/update.rs, `clean_up_old`). }
procedure FreeKept;
var
  I: Integer;
begin
  for I := 1 to 99 do
    DeleteFile(Kept + IntToStr(I));
  if not FileExists(Kept) or DeleteFile(Kept) then
    Exit;
  for I := 1 to 99 do
    if not FileExists(Kept + IntToStr(I)) and RenameFile(Kept, Kept + IntToStr(I)) then
      Break;
end;

{ Puts the old program file back when there is none. Returns whether there is one now. }
function PutOldBack: Boolean;
begin
  Result := FileExists(Exe) or (HasBackup and BecomeExe(Kept));
end;

{ Deletes `Key`\command when it starts this program file, and the keys above it once they are
  empty (an empty one hides Windows' own), up to but not including `Top`. }
procedure HandBack(Key, Top: String);
var
  Command: String;
begin
  if not RegQueryStringValue(HKCU, Key + '\command', '', Command) then
    Exit;
  if Pos(Lowercase('"' + Exe + '"'), Lowercase(Command)) <> 1 then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKCU, Key + '\command');
  while (CompareText(Key, Top) <> 0) and RegDeleteKeyIfEmpty(HKCU, Key) do
    Key := ExtractFileDir(Key);
  Log('Handed back to File Explorer: ' + Key);
end;

{ No Flutto is left to open folders with: File Explorer opens them again, and Win+E. What
  `flutto --restore-explorer` does, for when there is no program to run
  (crates/core/src/folder_handler.rs). The setting and Flutto's own record of what was there before
  stay, so an Flutto installed later takes folders over again. }
procedure HandFoldersBack;
begin
  HandBack('Software\Classes\Folder\shell\open', 'Software\Classes\Folder');
  HandBack('Software\Classes\Folder\shell\explore', 'Software\Classes\Folder');
  HandBack('Software\Classes\Folder\shell\opennewwindow', 'Software\Classes\Folder');
  HandBack('Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow',
    'Software\Classes\CLSID');
end;

{ Ask a running Flutto to quit. Nothing happens when none is running. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Location: String;
begin
  Result := '';
  { Refuse before executing or replacing anything, including silent updates. }
  if FileExists(ExpandConstant('{app}\portable')) or
     FileExists(ExpandConstant('{app}\portable.txt')) or
     DirExists(ExpandConstant('{app}\data')) or
     FileExists(ExpandConstant('{app}\arke.exe')) then
  begin
    Result := CustomMessage('PortableFolder');
    Exit;
  end;
  Exe := ExpandConstant('{app}\flutto.exe');
  Kept := Exe + '.kept';
  Updating := RegKeyExists(HKA, UninstallKey);
  { Read this before Setup writes its own InstallLocation. }
  PreviousHere := Updating and RegQueryStringValue(HKA, UninstallKey, 'InstallLocation', Location) and
    (CompareText(RemoveBackslashUnlessRoot(Location), ExtractFileDir(Exe)) = 0);
  if not RegQueryStringValue(HKA, UninstallKey, 'DisplayVersion', KeptVersion) then
    KeptVersion := '';
  if FileExists(Exe) then
  begin
    { Returns once Flutto is gone (up to 10 s). What still runs keeps the old file. }
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end
  else if HasBackup then
    Exec(Kept, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

{ The new program file is there as flutto.exe.new (before [Run]): it takes the place of the old one if
  it starts, which security software may prevent. On a first install there is nothing to lose. }
procedure PutNewIn;
var
  New: String;
  Code: Integer;
begin
  StartedByRun := True;
  New := Exe + '.new';
  if Exec(New, '--version', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0)
    or not FileExists(Exe) and not FileExists(Kept) then
  begin
    if not FileExists(Exe) then
      Installed := BecomeExe(New)
    else
    begin
      FreeKept;
      { A hard link costs no second copy. On volumes without links, make a
        separate copy without overwriting a busy backup. Never move Exe away. }
      SavedOld := LinkBackup(Kept, Exe, 0);
      if not SavedOld then
        SavedOld := CopyFile(Exe, Kept, True);
      if SavedOld then
        Installed := RenamePatiently(New, Exe, True)
      else
        Log('Could not back up the old executable; leaving it in place');
    end;
  end
  else
    Log(Format('The new version does not start: %d', [Code]));
  if Installed then
    Exit;
  PutOldBack;
  DeleteFile(New);
  { By hand: the last page says Flutto was installed. }
  if not WizardSilent then
    MsgBox(SetupMessage(msgSetupAborted), mbError, MB_OK);
end;

{ What is done after a failure, with the old version back or not. }
procedure AfterFailure(Back: Boolean);
var
  Code: Integer;
  Source, Arguments: String;
  KeptRuns: Boolean;
begin
  KeptRuns := not Back and HasBackup;
  { Flutto would find the download again and put it in by itself, over and over. The file itself is
    in use while Setup runs. }
  Source := ExpandConstant('{srcexe}');
  if Pos('\flutto\updates\', Lowercase(Source)) > 0 then
  begin
    DeleteFile(Source + '.failed');
    RenameFile(Source + '.minisig', Source + '.failed');
  end;
  { Windows' list of apps got the new version's number when the files went in. }
  if (Back or KeptRuns) and (KeptVersion <> '') then
    RegWriteStringValue(HKA, UninstallKey, 'DisplayVersion', KeptVersion);
  if not Back then
    HandFoldersBack;
  if KeptRuns or (not StartedByRun and Back and WizardSilent and HasParam('/LAUNCH')) then
  begin
    Arguments := '--after-update 0';
    if HasParam('/BACKGROUND') then
      Arguments := '--from-setup --background';
    if KeptRuns then
    begin
      if not ExecAsOriginalUser(Kept, Arguments, '', SW_SHOWNORMAL, ewNoWait, Code) then
        Log(Format('flutto.exe.kept does not start: %d', [Code]));
    end
    else
      ExecAsOriginalUser(Exe, Arguments, '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
  Log(Format('Flutto was not installed. Previous version present: %d, as flutto.exe.kept: %d', [Ord(Back), Ord(KeptRuns)]));
  if DirExists(ExpandConstant('{localappdata}\Flutto')) then
    CopyFile(ExpandConstant('{log}'), ExpandConstant('{localappdata}\Flutto\setup-failed.log'), False);
end;

{ A killed Setup can leave a staged uninstaller. Only discard exact copies
  of the installed uninstaller after a successful retry. }
procedure RemoveStagedUninstaller;
var
  Found: TFindRec;
  Current, Candidate, Digest: String;
  Size: Integer;
begin
  Current := ExpandConstant('{uninstallexe}');
  if not FileSize(Current, Size) then
    Exit;
  if not FindFirst(ExpandConstant('{app}\is-??????????.tmp'), Found) then
    Exit;
  try
    Digest := '';
    repeat
      if (Found.SizeHigh = 0) and (Found.SizeLow = Size) and ((Found.Attributes and $410) = 0) then
      begin
        Candidate := ExpandConstant('{app}\') + Found.Name;
        try
          if Digest = '' then
            Digest := GetSHA256OfFile(Current);
          if (Digest <> '') and (GetSHA256OfFile(Candidate) = Digest) then
            if DeleteFile(Candidate) then
              Log('Removed duplicate staged uninstaller');
        except
          Log('Skipping unreadable setup residue');
        end;
      end;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

{ The last thing Setup does, after a failure and a cancel too. }
procedure DeinitializeSetup;
var
  Back: Boolean;
begin
  if Exe = '' then
    Exit;
  { Looked at again: the new one may be gone by now, before or after [Run] tried to start it. }
  if not FileExists(Exe) then
  begin
    Installed := False;
    StartedByRun := False;
  end;
  Back := PutOldBack;
  { Stays while something still runs from it. }
  if Installed and Back then
  begin
    DeleteFile(Kept);
    if PreviousHere then
      RemoveStagedUninstaller;
  end;
  if not Installed or not Back then
    AfterFailure(Back);
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if not Installed or not FileExists(Exe) then
    Result := ExitPutBack;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Params: String;
  Code, I: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    if HasParam('/KEEPSETTINGS') then
      KeepSettings := True
    else if HasParam('/REMOVESETTINGS') then
      KeepSettings := False
    else if UninstallSilent then
      KeepSettings := True
    else
      KeepSettings := MsgBox(CustomMessage('KeepSettings'), mbConfirmation, MB_YESNO) = IDYES;
    Params := '--uninstall --quiet';
    if KeepSettings then
      Params := Params + ' --keep-settings';
    Exec(ExpandConstant('{app}\flutto.exe'), Params, '', SW_HIDE, ewWaitUntilTerminated, Code);
    { Flutto has quit, but Windows may hold its exe a moment longer: wait until it can go. }
    for I := 1 to 30 do
    begin
      if not FileExists(ExpandConstant('{app}\flutto.exe')) then
        Break;
      if DeleteFile(ExpandConstant('{app}\flutto.exe')) then
        Break;
      Sleep(500);
    end;
  end;
  { There was no flutto.exe to undo it (#1723): folders would stay with a program that is gone. }
  if CurUninstallStep = usPostUninstall then
  begin
    Exe := ExpandConstant('{app}\flutto.exe');
    if not FileExists(Exe) then
      HandFoldersBack;
  end;
end;
