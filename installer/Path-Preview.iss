#ifndef PreviewRoot
  #error PreviewRoot must contain the rebuilt Path preview
#endif
#ifndef SetupArt
  #error SetupArt must contain the native. installer assets
#endif
#if GetVersionNumbersString(PreviewRoot + "\current\Path.exe") != "0.3.17.0"
  #error Expected Path 0.3.17 Preview
#endif

[Setup]
AppId=native.Path.Rebuilt.Preview
AppName=Path
AppVersion=0.3.17
VersionInfoVersion=0.3.17
VersionInfoProductVersion=0.3.17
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
OutputBaseFilename=Path-Rebuilt-Preview-Setup-0.3.17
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
Source: "{#PreviewRoot}\current\Path.exe"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewRoot}\current\directlook.exe"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewRoot}\current\path_dialog.dll"; DestDir: "{app}\current"; Flags: ignoreversion
Source: "{#PreviewRoot}\current\dialog-x86\path_dialog.dll"; DestDir: "{app}\current\dialog-x86"; Flags: ignoreversion
Source: "{#PreviewRoot}\.portable"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PreviewRoot}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#PreviewRoot}\data\settings.toml"; DestDir: "{app}\data"; Flags: onlyifdoesntexist uninsneveruninstall

[InstallDelete]
Type: files; Name: "{autoprograms}\native.\Path Preview 0.3.2.lnk"
Type: files; Name: "{autoprograms}\native.\Path Rebuilt Preview.lnk"

[Icons]
Name: "{autoprograms}\native.\Path"; Filename: "{app}\current\Path.exe"; AppUserModelID: "native.Path.Rebuilt.Preview"; IconFilename: "{app}\current\Path.exe"

[Run]
Filename: "{app}\current\Path.exe"; Parameters: "--register-path-folders"; Flags: runhidden waituntilterminated; Tasks: pathfolders
Filename: "{app}\current\Path.exe"; Parameters: "--register-path-dialogs"; Flags: runhidden waituntilterminated; Tasks: pathdialogs
Filename: "{app}\current\Path.exe"; Description: "Открыть Path"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\current\Path.exe"; Parameters: "--restore-windows-dialogs"; Flags: runhidden waituntilterminated; RunOnceId: "PathDialogRestore"
Filename: "{app}\current\Path.exe"; Parameters: "--restore-explorer-folders"; Flags: runhidden waituntilterminated; RunOnceId: "PathFolderRestore"

[Messages]
WelcomeLabel1=Установка Path
WelcomeLabel2=Файловый менеджер native. для Windows.
