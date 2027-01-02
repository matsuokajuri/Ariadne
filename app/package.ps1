# 打包：把编译好的程序和许可证放到一起，压成免安装版，再做一个安装程序。
#
#   pwsh app/package.ps1                                       用 target\dist 里的，放进 target\package
#   pwsh app/package.ps1 -From D:\build\dist -To D:\out
#   pwsh app/package.ps1 -Ghostscript D:\gs                     gswin64c.exe 在别处
#
# 安装程序的外壳另外编，按最普通的处理器来，这样在 Ariadne 运行不了的电脑上也能说明原因：
#
#   $env:RUSTFLAGS = '-C target-feature=+crt-static'; cargo build --profile setup -p ariadne-setup; $env:RUSTFLAGS = $null
#
# 免安装版旁边有 ariadne-data 文件夹，设置和记录就都存在那里（src/memory.rs）。
param(
    [string]$From = "$PSScriptRoot\..\target\dist",
    [string]$To = "$PSScriptRoot\..\target\package",
    # 里面要有 gswin64c.exe 和 gswin64c-LICENSE.txt；没有就不带，看不了 EPS、PS 和旧版 AI。
    [string]$Ghostscript = $From,
    # 里面要有 ariadne-setup.exe 和 ariadne-pack.exe；没有就只做免安装版。
    [string]$Setup = "$PSScriptRoot\..\target\setup"
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$exe = (Resolve-Path "$From\ariadne.exe").Path
$version = (Get-Item $exe).VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+') { throw "$exe 里没有版本号" }

New-Item -ItemType Directory -Force $To | Out-Null
$To = (Resolve-Path $To).Path
# 多套一层，-To 指到装着 Ariadne 的文件夹也不会把装好的删掉。
$own = "$To\files\Ariadne"
if (Test-Path $own) { Remove-Item -Recurse -Force $own }
New-Item -ItemType Directory $own | Out-Null

$files = @(
    $exe
    "$root\LICENSE"
    "$root\LICENSE-MIT"
    "$root\app\THIRD-PARTY.md"
    "$root\app\ariadne\sounds\MuseScore_General_License.md"
)
if (Test-Path "$Ghostscript\gswin64c.exe") {
    # 许可证要求两样一起给。
    $files += "$Ghostscript\gswin64c.exe", "$Ghostscript\gswin64c-LICENSE.txt"
} else {
    Write-Warning '没有 gswin64c.exe，这一份看不了 EPS、PS 和旧版 AI 文件'
}
$files | ForEach-Object { Copy-Item $_ $own }

# 安装程序用的就到这里，下面只有免安装版有。
New-Item -ItemType Directory "$own\ariadne-data" | Out-Null
@'
Ariadne 免安装版的设置、历史记录和崩溃记录保存在此文件夹中。
删除此文件夹后，Ariadne 将改为保存在 %LOCALAPPDATA%\Ariadne。

The portable edition of Ariadne keeps its settings, history and crash records in this folder.
If this folder is deleted, Ariadne uses %LOCALAPPDATA%\Ariadne instead.
'@ | Set-Content -Encoding utf8BOM "$own\ariadne-data\README.txt"

$zip = "$To\Ariadne-$version-x64-portable.zip"
if (Test-Path $zip) { Remove-Item $zip }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($own, $zip, 'Optimal', $true)
Remove-Item -Recurse "$own\ariadne-data"

$stub = "$Setup\ariadne-setup.exe"
if (Test-Path $stub) {
    $its = (Get-Item $stub).VersionInfo.ProductVersion
    if ($its -ne $version) { throw "安装程序的版本是 $its，Ariadne 的是 $version" }
    # 压缩级别 9：打包慢一点，文件小一点，安装一样快。
    & "$Setup\ariadne-pack.exe" $stub $version 9 "$To\Ariadne-$version-x64-setup.exe" (Get-ChildItem $own -File).FullName
    if ($LASTEXITCODE) { throw '没有做成安装程序' }
} else {
    Write-Warning '没有 ariadne-setup.exe，只做了免安装版'
}

Get-ChildItem $To -File -Include *.zip, *.exe -Recurse -Depth 0 | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content "$To\SHA256SUMS.txt"
Get-ChildItem $To -File | Format-Table Name, Length
