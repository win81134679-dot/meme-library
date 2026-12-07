# 編 Windows 安裝程式與 Android release APK。只編譯，不執行安裝檔；要裝由使用者自己雙擊。
#
# 桌面：cargo build --release（--remap-path-prefix 去掉本機路徑）→ 掃 exe 有沒有本機路徑 → ISCC → out\installer\梗圖庫-Setup-v<版本>.exe
# dist\ 只放已發佈的正式版，由 tools\publish_release.py 在 gh release create 成功後才放進去。
# 用法：powershell -File tools\build-installer.ps1 [-SkipCargo] [-Apk] [-SkipDesktop] [-SelfTest]
#   -SkipCargo      不重編，直接用 target 裡現有的 exe（仍會掃路徑）
#   -Apk            另外跑 gradle assembleRelease，用 apksigner 驗簽，複製成 out\installer\梗圖庫-v<版本>.apk
#   -SkipDesktop    只做 -Apk，不編桌面也不打包安裝檔
#   -SelfTest       只驗路徑掃描器：含本機路徑的假檔要被抓到、乾淨的假檔要過；假檔留在 out\selftest\
#   -ExtraCargoArgs 附加給 cargo build 的參數，例如 '--config','profile.release.package.meme-core.codegen-units=22'
# CARGO_TARGET_DIR 有設就用它（worktree 共用主專案已編過的 target），沒設用 desktop\target。
[CmdletBinding()]
param(
  [switch]$SkipCargo,
  [switch]$Apk,
  [switch]$SkipDesktop,
  [switch]$SelfTest,
  [string[]]$ExtraCargoArgs = @()
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $root 'desktop'
$scanner = Join-Path $PSScriptRoot 'scan_local_paths.py'
$triple = 'x86_64-pc-windows-msvc'
# 原本 30 MB；編輯器的 6 套字型（docs\legal\字型授權.md）壓縮後約佔 27 MB，2026-12-07 調成 40
$maxSetupMB = 40
# powershell -File 會把 'a','b' 收成一個字串 "a,b"，這裡拆回來
$ExtraCargoArgs = @($ExtraCargoArgs | ForEach-Object { $_ -split ',' } | Where-Object { $_ })

$officePython = Join-Path $env:USERPROFILE '.venvs\office\Scripts\python.exe'
$python = if (Test-Path -LiteralPath $officePython) { $officePython } else { 'python' }

function Invoke-PathScan([string[]]$Files) {
  & $python -I $scanner @Files | Out-Host
  return $LASTEXITCODE
}

if ($SelfTest) {
  $dir = Join-Path $root 'out\selftest'
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  $home8 = $env:USERPROFILE
  $leakPath = "$home8\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\serde-1.0.0\src\lib.rs"
  $junk = [byte[]](0..255)
  $utf8 = [Text.Encoding]::UTF8
  $utf16 = [Text.Encoding]::Unicode
  [IO.File]::WriteAllBytes((Join-Path $dir 'dirty-utf8.bin'), [byte[]]($junk + $utf8.GetBytes($leakPath) + $junk))
  [IO.File]::WriteAllBytes((Join-Path $dir 'dirty-utf16.bin'), [byte[]]($junk + $utf16.GetBytes($leakPath) + $junk))
  [IO.File]::WriteAllBytes((Join-Path $dir 'clean.bin'), [byte[]]($junk + $utf8.GetBytes('home\.cargo\registry\src\crates\serde\src\lib.rs') + $junk))
  $failed = @()
  foreach ($case in @(@('dirty-utf8.bin', 1), @('dirty-utf16.bin', 1), @('clean.bin', 0))) {
    $file = Join-Path $dir $case[0]
    $code = Invoke-PathScan @($file)
    Write-Host "掃描 $($case[0]) → 結束碼 $code（預期 $($case[1])）"
    if ($code -ne $case[1]) { $failed += $case[0] }
  }
  if ($failed) { throw "路徑掃描自檢失敗：$($failed -join ', ')" }
  Write-Host '自檢通過：含本機路徑的假檔被抓到（UTF-8 與 UTF-16LE），乾淨的假檔通過。'
  return
}

# 版本號的正本是 repo 根目錄的 VERSION（tools\bump_version.py 改）；Cargo.toml 跟它不同時 cargo 本身就編不過
$version = (Get-Content -LiteralPath (Join-Path $root 'VERSION') -Encoding ASCII -TotalCount 1).Trim()
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "VERSION 不是 x.y.z：$version" }
$buildOut = Join-Path $root 'out\installer'
New-Item -ItemType Directory -Force -Path $buildOut | Out-Null

if (-not $SkipDesktop) {
  $iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
  if (-not $iscc) { throw '找不到 Inno Setup 6（找過 %LOCALAPPDATA%\Programs、Program Files (x86)、Program Files；winget install JRSoftware.InnoSetup）' }

  $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $desktop 'target' }
  $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
  if ([IO.Path]::GetFullPath($targetDir).StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase)) {
    throw "CARGO_TARGET_DIR 不能在 Temp 底下（Bitdefender 會盯）：$targetDir"
  }
  $outDir = Join-Path $targetDir "$triple\release"

  if (-not $SkipCargo) {
    $registry = Join-Path $env:USERPROFILE '.cargo\registry\src'
    $sep = [char]0x1f
    # rustc 用最後一條符合的規則：越具體越後面。目標資料夾與 desktop 是兩個互不包含的子樹，順序無所謂。
    $remaps = @("--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$registry=crates")
    $targetParent = Split-Path -Parent $targetDir
    if ($targetParent -and ($targetParent -ne $desktop)) { $remaps += "--remap-path-prefix=$targetParent=meme-target" }
    $remaps += "--remap-path-prefix=$desktop=meme"
    $env:CARGO_ENCODED_RUSTFLAGS = $remaps -join $sep
    Push-Location $desktop
    $ErrorActionPreference = 'Continue'  # cargo 的進度印在 stderr；成敗只看結束碼
    try {
      # 帶 --target 才不會把 build script 也套上這組 RUSTFLAGS，主專案已編好的 build script 直接重用
      cargo build --offline --release --target $triple -p meme-cli -p meme-gui @ExtraCargoArgs
      if ($LASTEXITCODE) { throw "cargo build 失敗（exit $LASTEXITCODE）" }
    } finally {
      Pop-Location
      $ErrorActionPreference = 'Stop'
      Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    }
  }

  $exes = @('meme-gui.exe', 'meme.exe') | ForEach-Object { Join-Path $outDir $_ }
  foreach ($p in $exes) { if (-not (Test-Path -LiteralPath $p)) { throw "沒有 $p" } }
  $scanCode = Invoke-PathScan $exes
  if ($scanCode) { throw 'exe 裡還有本機路徑，不能打包（上面列出位置）。' }

  & $iscc /Q "/DAppVersion=$version" "/DReleaseDir=$outDir" "/DOutputDir=$buildOut" (Join-Path $root 'installer\meme.iss')
  if ($LASTEXITCODE) { throw "安裝程式編譯失敗（ISCC exit $LASTEXITCODE）" }

  $setup = Join-Path $buildOut "梗圖庫-Setup-v$version.exe"
  $setupMB = (Get-Item -LiteralPath $setup).Length / 1MB
  $hash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash
  "$hash  $(Split-Path -Leaf $setup)" | Set-Content -LiteralPath "$setup.sha256" -Encoding ASCII
  Write-Host "安裝檔：$setup"
  Write-Host "大小：$([math]::Round($setupMB, 2)) MB"
  Write-Host "SHA-256：$hash"
  if ($setupMB -gt $maxSetupMB) { throw "安裝檔 $([math]::Round($setupMB, 2)) MB 超過 $maxSetupMB MB 的上限" }
  if ((Invoke-PathScan @($setup)) -ne 0) { throw '安裝檔本身含有本機路徑。' }
}

if ($Apk) {
  $android = Join-Path $root 'android'
  $apkVersion = $version
  if (-not $env:JAVA_HOME) {
    $jbr = 'C:\Program Files\Android\Android Studio\jbr'
    if (-not (Test-Path -LiteralPath "$jbr\bin\java.exe")) { throw '沒有 JAVA_HOME，也找不到 Android Studio 的 jbr' }
    $env:JAVA_HOME = $jbr
  }
  if (-not $env:ANDROID_HOME) { throw '沒設 ANDROID_HOME（Android SDK 位置）' }

  Push-Location $android
  $ErrorActionPreference = 'Continue'
  try {
    & .\gradlew.bat assembleRelease
    if ($LASTEXITCODE) { throw "gradle assembleRelease 失敗（exit $LASTEXITCODE）" }
  } finally { Pop-Location; $ErrorActionPreference = 'Stop' }

  # android\build.gradle.kts 在專案路徑含非 ASCII 時把建置輸出改放 ~\.meme-build\<模組>
  $candidates = @((Join-Path $env:USERPROFILE '.meme-build\app\outputs\apk\release\app-release.apk'), (Join-Path $android 'app\build\outputs\apk\release\app-release.apk'))
  $built = $candidates | Where-Object { Test-Path -LiteralPath $_ } |
    Sort-Object { (Get-Item -LiteralPath $_).LastWriteTime } -Descending | Select-Object -First 1
  if (-not $built) { throw "沒有 APK：$($candidates -join '、')" }
  $apksigner = Get-ChildItem -LiteralPath (Join-Path $env:ANDROID_HOME 'build-tools') -Directory |
    Sort-Object { [version]($_.Name -replace '[^0-9.].*$', '') } -Descending |
    ForEach-Object { Join-Path $_.FullName 'apksigner.bat' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
  if (-not $apksigner) { throw '找不到 apksigner.bat（Android SDK build-tools）' }

  $certs = & $apksigner verify --print-certs $built
  if ($LASTEXITCODE) { throw "apksigner verify 失敗（exit $LASTEXITCODE）" }
  $certs | ForEach-Object { Write-Host $_ }
  $apkSha = ($certs | Select-String 'certificate SHA-256 digest:\s*([0-9a-fA-F]+)').Matches[0].Groups[1].Value.ToLower()

  $propsFile = Join-Path $root 'signing\signing.properties'
  if (Test-Path -LiteralPath $propsFile) {
    $props = @{}
    Get-Content -LiteralPath $propsFile -Encoding ASCII | ForEach-Object { if ($_ -match '^([^=]+)=(.*)$') { $props[$Matches[1]] = $Matches[2] } }
    $keytool = Join-Path $env:JAVA_HOME 'bin\keytool.exe'
    $listing = & $keytool -list -keystore (Join-Path $root "signing\$($props['storeFile'])") -storepass $props['storePassword'] -alias $props['keyAlias']
    $jksSha = (($listing | Select-String 'SHA-256\):\s*([0-9A-F:]+)').Matches[0].Groups[1].Value -replace ':', '').ToLower()
    if ($apkSha -ne $jksSha) { throw "APK 的簽章憑證（$apkSha）不是 meme-release.jks 的（$jksSha）" }
    Write-Host "憑證確認：APK 是 meme-release.jks 簽的（SHA-256 $apkSha）"
  } else {
    Write-Warning '沒有 signing\signing.properties：這個 APK 是 debug 金鑰簽的，不能拿來發佈或升級。'
  }

  $apkOut = Join-Path $buildOut "梗圖庫-v$apkVersion.apk"
  Copy-Item -LiteralPath $built -Destination $apkOut -Force
  Write-Host "APK：$apkOut（$([math]::Round((Get-Item -LiteralPath $apkOut).Length / 1MB, 2)) MB）"
}
