; LumaView Windows Per-User Modern Chinese Installer (Inno Setup 6)
; Zero UAC, zero background services, registers Windows Default Apps file associations.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\stage"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist\release"
#endif

#ifndef OutputBase
  #define OutputBase "LumaView-Setup-" + AppVersion + "-x64"
#endif

[Setup]
AppId={{7E4C9A21-8B3F-4D62-9A15-6F8E2C4D7B91}
AppName=LumaView
AppVersion={#AppVersion}
AppVerName=LumaView {#AppVersion}
AppPublisher=LumaView
DefaultDirName={localappdata}\Programs\LumaView
DefaultGroupName=LumaView
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableDirPage=no
UsePreviousAppDir=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\lumaview.ico
UninstallDisplayIcon={app}\LumaView.exe
UninstallDisplayName=LumaView
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBase}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern dynamic
WizardSizePercent=110
CloseApplications=no
RestartApplications=no
DisableWelcomePage=no
ShowLanguageDialog=no
ChangesAssociations=yes

[Languages]
Name: "chinesesimp"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "快捷选项:"
Name: "fileassoc"; Description: "注册为 Windows 默认看图应用候选（含 JPG/PNG/WEBP/GIF/SVG/HEIC/AVIF/DNG 等独立格式图标）"; GroupDescription: "系统集成:"

[Files]
Source: "{#StageDir}\LumaView.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\LumaView"; Filename: "{app}\LumaView.exe"
Name: "{userdesktop}\LumaView"; Filename: "{app}\LumaView.exe"; Tasks: desktopicon

[Registry]
; App metadata
Root: HKCU; Subkey: "Software\LumaView"; ValueType: string; ValueName: "InstallDir"; ValueData: "{app}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView"; ValueType: string; ValueName: "Version"; ValueData: "{#AppVersion}"; Flags: uninsdeletekey

; Generic ProgID fallback: LumaView.Image
Root: HKCU; Subkey: "Software\Classes\LumaView.Image"; ValueType: string; ValueData: "LumaView 图片"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.Image\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",0"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.Image\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.Image\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.Image\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

; Per-format ProgIDs with dedicated embedded file-type icons (-101 .. -114)
Root: HKCU; Subkey: "Software\Classes\LumaView.PNG"; ValueType: string; ValueData: "PNG 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.PNG\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-101"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.PNG\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.PNG\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.PNG\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.JPG"; ValueType: string; ValueData: "JPEG 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JPG\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-102"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JPG\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JPG\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JPG\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.WEBP"; ValueType: string; ValueData: "WebP 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.WEBP\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-103"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.WEBP\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.WEBP\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.WEBP\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.GIF"; ValueType: string; ValueData: "GIF 动图"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.GIF\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-104"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.GIF\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.GIF\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.GIF\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.SVG"; ValueType: string; ValueData: "SVG 矢量图形"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.SVG\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-105"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.SVG\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.SVG\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.SVG\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.BMP"; ValueType: string; ValueData: "BMP 位图"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.BMP\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-106"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.BMP\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.BMP\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.BMP\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.ICO"; ValueType: string; ValueData: "ICO 图标"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.ICO\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-107"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.ICO\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.ICO\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.ICO\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.TIFF"; ValueType: string; ValueData: "TIFF 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TIFF\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-108"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TIFF\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TIFF\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TIFF\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.HEIC"; ValueType: string; ValueData: "HEIC 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.HEIC\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-109"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.HEIC\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.HEIC\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.HEIC\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.AVIF"; ValueType: string; ValueData: "AVIF 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.AVIF\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-110"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.AVIF\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.AVIF\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.AVIF\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.DNG"; ValueType: string; ValueData: "DNG RAW 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.DNG\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-111"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.DNG\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.DNG\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.DNG\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.TGA"; ValueType: string; ValueData: "TGA 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TGA\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-112"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TGA\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TGA\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.TGA\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.QOI"; ValueType: string; ValueData: "QOI 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.QOI\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-113"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.QOI\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.QOI\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.QOI\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\LumaView.JXR"; ValueType: string; ValueData: "JPEG XR 图像"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JXR\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",-114"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JXR\shell\open"; ValueType: string; ValueData: "使用 LumaView 打开"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JXR\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\LumaView.JXR\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey

; Applications\LumaView.exe
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "LumaView"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\DefaultIcon"; ValueType: string; ValueData: """{app}\LumaView.exe"",0"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\shell\open\command"; ValueType: string; ValueData: """{app}\LumaView.exe"" ""%1"""; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".jpg"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".jpeg"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".jpe"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".png"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".webp"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".gif"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".bmp"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".ico"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".tif"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".tiff"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".tga"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".qoi"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".svg"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".svgz"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".jxr"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".wdp"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".hdp"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".heic"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".heif"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".avif"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\LumaView.exe\SupportedTypes"; ValueType: none; ValueName: ".dng"; Tasks: fileassoc; Flags: uninsdeletekey

; OpenWithProgids for all supported formats
Root: HKCU; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jpe\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: none; ValueName: "LumaView.PNG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: none; ValueName: "LumaView.WEBP"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.gif\OpenWithProgids"; ValueType: none; ValueName: "LumaView.GIF"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.bmp\OpenWithProgids"; ValueType: none; ValueName: "LumaView.BMP"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ico\OpenWithProgids"; ValueType: none; ValueName: "LumaView.ICO"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tif\OpenWithProgids"; ValueType: none; ValueName: "LumaView.TIFF"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tiff\OpenWithProgids"; ValueType: none; ValueName: "LumaView.TIFF"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tga\OpenWithProgids"; ValueType: none; ValueName: "LumaView.TGA"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.qoi\OpenWithProgids"; ValueType: none; ValueName: "LumaView.QOI"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.svg\OpenWithProgids"; ValueType: none; ValueName: "LumaView.SVG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.svgz\OpenWithProgids"; ValueType: none; ValueName: "LumaView.SVG"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jxr\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.wdp\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.hdp\OpenWithProgids"; ValueType: none; ValueName: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.heic\OpenWithProgids"; ValueType: none; ValueName: "LumaView.HEIC"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.heif\OpenWithProgids"; ValueType: none; ValueName: "LumaView.HEIC"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.avif\OpenWithProgids"; ValueType: none; ValueName: "LumaView.AVIF"; Tasks: fileassoc; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dng\OpenWithProgids"; ValueType: none; ValueName: "LumaView.DNG"; Tasks: fileassoc; Flags: uninsdeletevalue

; Windows 10/11 RegisteredApplications + Capabilities (makes LumaView appear in Default Apps settings!)
Root: HKCU; Subkey: "Software\LumaView\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "LumaView"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "极致轻量化多窗口看图与按需图像编辑工具"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpg"; ValueData: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpeg"; ValueData: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpe"; ValueData: "LumaView.JPG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".png"; ValueData: "LumaView.PNG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webp"; ValueData: "LumaView.WEBP"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".gif"; ValueData: "LumaView.GIF"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".bmp"; ValueData: "LumaView.BMP"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ico"; ValueData: "LumaView.ICO"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tif"; ValueData: "LumaView.TIFF"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tiff"; ValueData: "LumaView.TIFF"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tga"; ValueData: "LumaView.TGA"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".qoi"; ValueData: "LumaView.QOI"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "LumaView.SVG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svgz"; ValueData: "LumaView.SVG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jxr"; ValueData: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wdp"; ValueData: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".hdp"; ValueData: "LumaView.JXR"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heic"; ValueData: "LumaView.HEIC"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heif"; ValueData: "LumaView.HEIC"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".avif"; ValueData: "LumaView.AVIF"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\LumaView\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dng"; ValueData: "LumaView.DNG"; Tasks: fileassoc; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "LumaView"; ValueData: "Software\LumaView\Capabilities"; Tasks: fileassoc; Flags: uninsdeletevalue

[Run]
Filename: "{app}\LumaView.exe"; Description: "立即启动 LumaView"; Flags: nowait postinstall skipifsilent

[Code]
function ViewerRunning(): Boolean;
begin
  Result := CheckForMutexes('Local\LumaView-SingleInstance-v1');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if ViewerRunning() then
    Result := '请保存编辑并关闭所有 LumaView 窗口，然后重试。';
end;

function InitializeUninstall(): Boolean;
begin
  Result := not ViewerRunning();
  if not Result then
    SuppressibleMsgBox('请保存编辑并退出 LumaView，再重新卸载。', mbInformation, MB_OK, IDOK);
end;
