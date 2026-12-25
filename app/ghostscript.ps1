# 编译 Ghostscript，放到 Ariadne 旁边：看 EPS、PS 和老版本的 AI 要用它。
#
#   pwsh app/ghostscript.ps1                    放进 target\dist
#   pwsh app/ghostscript.ps1 -To D:\Ariadne     放进别的文件夹
#
# 用的是官方源码，加上 ghostscript.patch 里的几处修改（竖排的字），再关掉用不上的部分。
# 许可证是 AGPL-3.0：把编译好的 gswin64c.exe 给别人时，要一起给 gswin64c-LICENSE.txt，
# 里面写着源码在哪里下载、改了什么。
param(
    [string]$To = "$PSScriptRoot\..\target\dist",
    # 源码和编译的中间文件放哪里；路径太长编不了的话换个短的。
    [string]$Work = "$PSScriptRoot\..\target\ghostscript",
    # 已经下载好的源码包。
    [string]$Archive
)
$ErrorActionPreference = 'Stop'
$version = '10.08.1'
$url = "https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/download/gs10081/ghostscript-$version.tar.xz"
$sha256 = 'd0fd005b1c4bdefdc7f4810c944854475579cd0d64dfdb4aca45203d8744eca8'

New-Item -ItemType Directory -Force $To, $Work | Out-Null
$To, $Work = (Resolve-Path $To).Path, (Resolve-Path $Work).Path
if (-not $Archive) {
    $Archive = "$Work\ghostscript-$version.tar.xz"
    if (-not (Test-Path $Archive)) { Invoke-WebRequest $url -OutFile $Archive }
}
if ((Get-FileHash $Archive -Algorithm SHA256).Hash -ne $sha256) { throw "$Archive 与官方文件的校验值不一致，已停止" }
$source = "$Work\ghostscript-$version"
if (-not (Test-Path "$source\psi\msvc.mak")) {
    & "$env:SystemRoot\System32\tar.exe" -xf $Archive -C $Work
    if ($LASTEXITCODE) { throw '无法解压源代码包' }
    # 源码可能就在 Ariadne 的仓库里面；不让 git 往上找，否则它会当成别的仓库的文件跳过去。
    $env:GIT_CEILING_DIRECTORIES = $Work
    git -C $source -c core.autocrlf=false apply --verbose "$PSScriptRoot\ghostscript.patch"
    if ($LASTEXITCODE) {
        Remove-Item "$source\psi\msvc.mak"
        throw '无法应用补丁'
    }
}

if (-not (Get-Command nmake -ErrorAction Ignore)) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) { throw '未找到 Visual Studio 的 C++ 编译工具' }
    & "$env:SystemRoot\System32\cmd.exe" /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>nul && set" |
        ForEach-Object { if ($_ -match '^([^=]+)=(.*)$') { Set-Item "env:$($Matches[1])" $Matches[2] } }
}

# 只要“把 PostScript 画成 PDF”这一个输出，别的打印机驱动都不编。
$options = 'WIN64=', 'DEVSTUDIO=', 'MAKEDLL=0', 'DEBUG=0', 'BUILD_PCL=0', 'BUILD_XPS=0', 'BUILD_GPDL=0',
    'OCR_VERSION=0', 'EXTRACT_DEVS=', 'DEVICE_DEVS=', 'DEVICE_DEVS15=.\obj64\pdfwrite.dev'
$options += 2..21 | Where-Object { $_ -ne 15 } | ForEach-Object { "DEVICE_DEVS$_=" }
Push-Location $source
try {
    nmake /nologo /f psi\msvc.mak @options '.\bin\gswin64c.exe' > "$Work\build.log" 2>&1
    if ($LASTEXITCODE) { throw "编译失败，详见 $Work\build.log" }
} finally { Pop-Location }

Copy-Item "$source\bin\gswin64c.exe" $To
@"
gswin64c.exe 是 GPL Ghostscript $version（Copyright (C) Artifex Software, Inc.），
针对 Ariadne 有少量修改。官方源代码：
$url
修改内容附于文末，也包含在 Ariadne 的源代码中：
https://github.com/matsuokajuri/Ariadne/blob/main/app/ghostscript.patch

"@, (Get-Content "$source\LICENSE" -Raw), (Get-Content "$source\doc\COPYING" -Raw),
    (Get-Content "$PSScriptRoot\ghostscript.patch" -Raw) | Set-Content "$To\gswin64c-LICENSE.txt" -Encoding utf8
"已完成：$To\gswin64c.exe"
