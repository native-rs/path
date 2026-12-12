#ifndef BinaryDir
  #error BinaryDir must contain the compiled Path.exe
#endif
#ifndef PathVersion
  #error PathVersion must match the Cargo package version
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
Source: "..\vendor\native-sdk\crates\native-ui\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; DestName: "Inter-OFL.txt"; Flags: ignoreversion

[Tasks]
Name: "desktopicon"; Description: "Создать ярлык на рабочем столе"; Flags: unchecked
#ifndef PreviewBuild
Name: "folderverb"; Description: "Добавить «Открыть в Path» в меню папок"; Flags: unchecked
#endif

[Icons]
Name: "{autoprograms}\native.\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"
Name: "{autodesktop}\{#ProductName}"; Filename: "{app}\Path.exe"; AppUserModelID: "{#ShortcutAppId}"; Tasks: desktopicon

#ifndef PreviewBuild
[Registry]
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path"; ValueType: string; ValueData: "Открыть в Path"; Flags: uninsdeletekey; Tasks: folderverb
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\Path.exe"; Tasks: folderverb
Root: HKCU; Subkey: "Software\Classes\Directory\shell\native.Path\command"; ValueType: string; ValueData: """{app}\Path.exe"" ""%1"""; Tasks: folderverb
#endif

[Run]
#ifdef PreviewBuild
Filename: "{app}\Path.exe"; Parameters: "--native-register-preview"; Flags: runhidden waituntilterminated
#else
Filename: "{app}\Path.exe"; Parameters: "--native-register"; Flags: runhidden waituntilterminated
#endif
Filename: "{app}\Path.exe"; Description: "Открыть {#ProductName}"; Flags: nowait postinstall skipifsilent

[Messages]
WelcomeLabel1=Установка {#ProductName}
WelcomeLabel2=Файловый менеджер native. для Windows.

[Code]
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    if not SaveStringToFile(ExpandConstant('{app}\installed.path'), '{#ShortcutAppId}', False) then
      RaiseException('Не удалось завершить установку Path.');
end;

[UninstallDelete]
Type: files; Name: "{app}\installed.path"
