<#
.SYNOPSIS
  開發用：在圖片檔的右鍵選單加「加入梗圖庫」（HKCU，不需要系統管理員；正式版由安裝程式寫）。
.DESCRIPTION
  指向 meme.exe 原地（不複製到別處）。多選時 Windows 逐檔叫起一個行程，每個行程各自呼叫 meme add，
  靠 sha256 去重，所以不需要行程之間協調。meme.exe 是主控台程式，直接叫會閃黑窗，
  所以中間墊 tools\meme-add-hidden.vbs（wscript 是 GUI 子系統）。
  只動 HKCU\Software\Classes\SystemFileAssociations\image\shell\MemeLibAdd 這一個子樹；
  那個位置已經有不是這支腳本寫的內容就拒絕覆蓋。
  Windows 11 要先切回傳統右鍵選單，項目才會在第一層，否則在「顯示其他選項」裡。
.PARAMETER Exe
  meme.exe 的路徑。預設是這個專案 desktop\target\release\meme.exe。
.PARAMETER Library
  庫資料夾。預設是 文件\梗圖庫。
.PARAMETER DryRun
  只印出會寫什麼，不寫登錄檔。
#>
[CmdletBinding()]
param(
    [string]$Exe,
    [string]$Library,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$Key = 'HKCU:\Software\Classes\SystemFileAssociations\image\shell\MemeLibAdd'
$Marker = 'MemeLibraryDev'
$Shim = Join-Path $PSScriptRoot 'meme-add-hidden.vbs'
if (-not $Exe) { $Exe = Join-Path $PSScriptRoot '..\desktop\target\release\meme.exe' }
if (-not $Library) { $Library = Join-Path ([Environment]::GetFolderPath('MyDocuments')) '梗圖庫' }

if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "找不到 meme.exe：$Exe（先在 desktop 跑 cargo build --release，或用 -Exe 指定）"
}
if (-not (Test-Path -LiteralPath $Shim -PathType Leaf)) { throw "找不到 $Shim" }
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$Shim = (Resolve-Path -LiteralPath $Shim).Path
$Wscript = Join-Path $env:SystemRoot 'System32\wscript.exe'
$Command = '"{0}" "{1}" "{2}" "{3}" "%1"' -f $Wscript, $Shim, $Exe, $Library

if (Test-Path -LiteralPath $Key) {
    $mine = (Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue).$Marker
    if ($mine -ne '1') { throw "$Key 已經有別人寫的內容，不覆蓋。" }
}

Write-Host "選單文字：加入梗圖庫"
Write-Host "指令：$Command"
if ($DryRun) { Write-Host '（DryRun，沒有寫登錄檔）'; return }

New-Item -Path $Key -Force | Out-Null
Set-ItemProperty -LiteralPath $Key -Name '(default)' -Value '加入梗圖庫'
Set-ItemProperty -LiteralPath $Key -Name 'Icon' -Value $Exe
Set-ItemProperty -LiteralPath $Key -Name 'MultiSelectModel' -Value 'Player'
Set-ItemProperty -LiteralPath $Key -Name $Marker -Value '1'
New-Item -Path "$Key\command" -Force | Out-Null
Set-ItemProperty -LiteralPath "$Key\command" -Name '(default)' -Value $Command

$back = (Get-ItemProperty -LiteralPath "$Key\command").'(default)'
if ($back -ne $Command) { throw '讀回來的指令跟寫的不一樣。' }
Write-Host '已寫入。到檔案總管對圖片按右鍵確認（Windows 11 若沒看到，Shift＋右鍵或「顯示其他選項」）。'
