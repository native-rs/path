#ifndef PreviewRoot
  #error PreviewRoot must contain the rebuilt Path preview
#endif
#ifndef PreviewBinaries
  #define PreviewBinaries PreviewRoot + "\current"
#endif
#ifndef PreviewBinariesX86
  #define PreviewBinariesX86 PreviewBinaries + "\dialog-x86"
#endif
#ifndef SetupArt
  #error SetupArt must contain the native. installer assets
#endif
#ifndef PathVersion
  #error PathVersion must match Path.exe
#endif
#if GetVersionNumbersString(PreviewBinaries + "\Path.exe") != PathVersion + ".0"
  #error PathVersion does not match Path.exe
#endif

[Setup]
AppId=native.Path.Rebuilt.Preview
AppName=Path
AppVersion={#PathVersion}
VersionInfoVersion={#PathVersion}
VersionInfoProductVersion={#PathVersion}
AppPublisher=native.
AppPublisherURL=https://github.com/native-rs
AppSupportURL=https://github.com/native-rs/path/issues
DefaultDirName={localappdata}\Programs\native Path Rebuilt Preview
DefaultGroupName=native.
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
WizardImageFile={#SetupArt}\setup-side.bmp
WizardSmallImageFile={#SetupArt}\setup-mark.bmp
SetupIconFile={#PreviewRoot}\assets\path.ico
UninstallDisplayIcon={app}\current\Path.exe
OutputBaseFilename=Path-Rebuilt-Preview-Setup-{#PathVersion}
Compression=lzma2/fast
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "pathfolders"; Description: "Открывать папки в Path"; GroupDescription: "Интеграция с Windows"; Flags: checkedonce
Name: "pathdialogs"; Description: "Использовать Path в системных окнах открытия и сохранения"; GroupDescription: "Интеграция с Windows"; Flags: checkedonce

[Files]
Source: "{#PreviewRoot}\current\installed.path"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewBinaries}\Path.exe"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewBinaries}\directlook.exe"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewBinaries}\path_dialog.dll"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewBinariesX86}\path_dialog.dll"; DestDir: "{app}\current\dialog-x86"; Flags: ignoreversion
Source: "{#PreviewRoot}\.portable"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PreviewRoot}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#PreviewRoot}\data\settings.toml"; DestDir: "{app}\data"; Flags: onlyifdoesntexist uninsneveruninstall

[InstallDelete]
Type: files; Name: "{autoprograms}\native.\Path Preview.lnk"
Type: files; Name: "{autoprograms}\native.\Path Preview 0.3.2.lnk"
Type: files; Name: "{autoprograms}\native.\Path Rebuilt Preview.lnk"

[Icons]
Name: "{autoprograms}\native.\Path"; Filename: "{app}\current\Path.exe"; AppUserModelID: "native.Path.Rebuilt.Preview"; IconFilename: "{app}\current\Path.exe"

[Run]
Filename: "{app}\current\Path.exe"; Parameters: "--native-register-preview"; Flags: runhidden waituntilterminated
Filename: "{app}\current\Path.exe"; Parameters: "--register-path-folders"; Flags: runhidden waituntilterminated; Tasks: pathfolders
Filename: "{app}\current\Path.exe"; Parameters: "--register-path-dialogs"; Flags: runhidden waituntilterminated; Tasks: pathdialogs
Filename: "{app}\current\Path.exe"; Description: "Открыть Path"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\current\Path.exe"; Parameters: "--restore-windows-dialogs"; Flags: runhidden waituntilterminated; RunOnceId: "PathDialogRestore"
Filename: "{app}\current\Path.exe"; Parameters: "--restore-explorer-folders"; Flags: runhidden waituntilterminated; RunOnceId: "PathFolderRestore"

[UninstallDelete]
Type: files; Name: "{app}\data\rebuilt-update\Path-Rebuilt-Preview-Setup.exe"
Type: files; Name: "{app}\data\rebuilt-update\download.part"
Type: files; Name: "{app}\data\rebuilt-update\cache.lock"
Type: dirifempty; Name: "{app}\data\rebuilt-update"

[Messages]
WelcomeLabel1=Установка Path
WelcomeLabel2=Файловый менеджер native. для Windows.
