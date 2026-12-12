#ifndef BinaryDir
  #error BinaryDir must contain the compiled Path.exe
#endif
#ifndef PathVersion
  #error PathVersion must match the Cargo package version
#endif
#if GetVersionNumbersString(BinaryDir + "\Path.exe") != PathVersion + ".0"
  #error PathVersion does not match the version embedded in Path.exe
#endif

#ifdef PreviewBuild
  #define ProductId "native.Path.Preview.Setup"
  #define ShortcutAppId "native.Path.Preview"
  #define ProductName "Path Preview"
#else
  #define ProductId "native.Path"
  #define ShortcutAppId "native.Path"
  #define ProductName "Path"
#endif

[Setup]
AppId={#ProductId}
AppName={#ProductName}
AppVersion={#PathVersion}
VersionInfoVersion={#PathVersion}
VersionInfoProductVersion={#PathVersion}
VersionInfoCompany=native.
AppPublisher=native.
AppPublisherURL=https://github.com/native-rs
AppSupportURL=https://github.com/native-rs/path/issues
AppUpdatesURL=https://github.com/native-rs/path/releases
DefaultDirName={localappdata}\Programs\native {#ProductName}
DefaultGroupName=native.
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
WizardImageFile=art\setup-side.bmp
WizardSmallImageFile=art\setup-mark.bmp
SetupIconFile=..\assets\path.ico
UninstallDisplayIcon={app}\Path.exe
OutputDir=..\dist
OutputBaseFilename={#ProductName}-Setup-{#PathVersion}
Compression=lzma2/fast
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Files]
Source: "{#BinaryDir}\Path.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\licenses\rustyfiles.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\licenses\gpui-apache.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\licenses\gravity-ui-icons.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\vendor\native-sdk\crates\native-ui\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; DestName: "Inter-OFL.txt"; Flags: ignoreversion

[Tasks]
Name: "desktopicon"; Description: "Создать ярлык на рабочем столе"; Flags: unchecked
#ifndef PreviewBuild
Name: "folderverb"; Description: "Добавить «Открыть в Path» в меню папок"; Flags: unchecked
Name: "folderdefault"; Description: "Открывать папки и Win+E в Path"; Flags: unchecked
#endif

[Icons]
Name: "{autoprograms}\native.\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"; IconFilename: "{app}\Path.exe"; IconIndex: 0; Check: not UsesDarkTaskbar
Name: "{autoprograms}\native.\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"; IconFilename: "{app}\Path.exe"; IconIndex: 1; Check: UsesDarkTaskbar
Name: "{autodesktop}\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"; IconFilename: "{app}\Path.exe"; IconIndex: 0; Tasks: desktopicon; Check: not UsesDarkTaskbar
Name: "{autodesktop}\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"; IconFilename: "{app}\Path.exe"; IconIndex: 1; Tasks: desktopicon; Check: UsesDarkTaskbar

#ifndef PreviewBuild
[Registry]
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path"; ValueType: string; ValueData: "Открыть в Path"; Flags: uninsdeletekey; Tasks: folderverb
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\Path.exe"; Tasks: folderverb
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path\command"; ValueType: string; ValueData: """{app}\Path.exe"" ""%1"""; Tasks: folderverb
#endif

[Run]
Filename: "{app}\Path.exe"; Description: "Открыть {#ProductName}"; Flags: nowait postinstall skipifsilent

[Messages]
WelcomeLabel1=Установка {#ProductName}
WelcomeLabel2=Файловый менеджер native. для Windows.

[Code]
function UsesDarkTaskbar: Boolean;
var
  Theme: Cardinal;
begin
  Theme := 1;
  RegQueryDWordValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize',
    'SystemUsesLightTheme', Theme);
  Result := Theme = 0;
end;

procedure CurStepChanged(CurStep: TSetupStep);
#ifndef PreviewBuild
var
  ResultCode: Integer;
#endif
begin
  if CurStep = ssPostInstall then begin
    if not SaveStringToFile(ExpandConstant('{app}\installed.path'), '{#ShortcutAppId}', False) then
      RaiseException('Не удалось завершить установку Path.');
#ifndef PreviewBuild
    if WizardIsTaskSelected('folderdefault') then
      if not Exec(ExpandConstant('{app}\Path.exe'), '--register-folder-launch', '',
        SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
        SuppressibleMsgBox('Не удалось настроить открытие папок в Path. Повторите действие в настройках приложения.',
          mbError, MB_OK, IDOK);
#endif
  end;
end;

#ifndef PreviewBuild
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if (CurUninstallStep = usUninstall) and FileExists(ExpandConstant('{app}\Path.exe')) then
    if not Exec(ExpandConstant('{app}\Path.exe'), '--restore-folder-launch', '',
      SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
      RaiseException('Не удалось восстановить прежнее открытие папок. Отключите эту функцию в Path и повторите удаление.');
end;
#endif

[UninstallDelete]
Type: files; Name: "{app}\installed.path"
