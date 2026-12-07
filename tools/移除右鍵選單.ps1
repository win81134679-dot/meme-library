<#
.SYNOPSIS
  移除 安裝右鍵選單.ps1 寫的「加入梗圖庫」。只刪那一個子樹，而且只刪有它自己標記的。
.PARAMETER DryRun
  只說會刪什麼，不動登錄檔。
#>
[CmdletBinding()]
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'

$Key = 'HKCU:\Software\Classes\SystemFileAssociations\image\shell\MemeLibAdd'
if (-not (Test-Path -LiteralPath $Key)) { Write-Host '本來就沒有，不用移除。'; return }
$mine = (Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue).MemeLibraryDev
if ($mine -ne '1') { throw "$Key 不是這個專案寫的，不動。" }
if ($DryRun) { Write-Host "（DryRun）會刪除 $Key"; return }
Remove-Item -LiteralPath $Key -Recurse
if (Test-Path -LiteralPath $Key) { throw '刪除後還在。' }
Write-Host '已移除。'
