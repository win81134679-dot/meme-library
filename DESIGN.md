---
name: 梗圖庫
description: 把散在各處的梗圖收進一個庫，打兩個字就找到、Enter 就複製；Windows（egui 自畫元件）與 Android（Compose Material 3）各自原生，另有一個固定深色的 IG 式編輯器。
derived_from: "..\\VPN快速傳檔工具\\DESIGN.md"
colors:
  primary: "#3B6FD8"
  primary-text: "#2F5FC9"
  on-primary: "#FFFFFF"
  primary-container: "#DAE2FF"
  on-primary-container: "#001946"
  secondary-container: "#DCE2F9"
  on-secondary-container: "#141B2C"
  tertiary: "#00849B"
  tertiary-container: "#A9EDFF"
  on-tertiary-container: "#001F26"
  icon-teal: "#14A3B8"
  surface: "#F8F9FF"
  surface-low: "#F2F3FA"
  surface-container: "#ECEEF4"
  surface-high: "#E6E8EF"
  surface-highest: "#E1E2E9"
  on-surface: "#191C20"
  on-surface-variant: "#44474F"
  outline: "#74777F"
  outline-variant: "#C4C6D0"
  inverse-surface: "#2E3036"
  inverse-on-surface: "#EFF0F7"
  inverse-primary: "#B1C5FF"
  success: "#1B7A43"
  error: "#BA1A1A"
  error-container: "#FFDAD6"
  on-error-container: "#410002"
  scrim: "rgba(0,0,0,.32)"
  checker: "#E9EBF1"
  favorite: "#E8B008"
  favorite-stroke: "#C28A00"
  primary-dark: "#B1C5FF"
  on-primary-dark: "#002C71"
  primary-container-dark: "#1E4396"
  secondary-container-dark: "#3F4759"
  tertiary-dark: "#5ED5F0"
  tertiary-container-dark: "#004E5C"
  surface-dark: "#111318"
  surface-low-dark: "#191C20"
  surface-container-dark: "#1D2024"
  surface-high-dark: "#282A2F"
  surface-highest-dark: "#33353A"
  on-surface-dark: "#E2E2E9"
  on-surface-variant-dark: "#C4C6D0"
  outline-dark: "#8E9099"
  outline-variant-dark: "#44474F"
  inverse-primary-dark: "#2F5FC9"
  success-dark: "#7DDC9A"
  error-dark: "#FFB4AB"
  error-container-dark: "#93000A"
  scrim-dark: "rgba(0,0,0,.5)"
  checker-dark: "#24272C"
  editor-bg: "#0E0F13"
  editor-bar: "#16181D"
  editor-sheet: "#1E2026"
  editor-float: "#2A2C32"
  editor-muted: "#9A9DA6"
  editor-tool: "rgba(255,255,255,.12)"
  editor-dim: "rgba(8,9,12,.62)"
typography:
  headline:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "22px"
    fontWeight: 700
  app-name:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "18px"
    fontWeight: 700
  title:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "16px"
    fontWeight: 700
  body-strong:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "15px"
    fontWeight: 700
  body:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "15px"
    fontWeight: 400
  group-label:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "14px"
    fontWeight: 700
  label-large:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "14px"
    fontWeight: 400
  label:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  caption:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "12px"
    fontWeight: 400
  badge:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "11px"
    fontWeight: 700
  pin:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "34px"
    fontWeight: 700
    letterSpacing: "6px"
    fontFeature: "tnum"
  meme-text:
    fontFamily: "Microsoft JhengHei UI, Microsoft JhengHei, sans-serif"
    fontSize: "44px"
    fontWeight: 900
    lineHeight: 1.1
    letterSpacing: "1px"
rounded:
  dialog: "28px"
  card: "24px"
  button: "20px"
  field: "16px"
  tile: "12px"
  chip: "10px"
  kbd: "6px"
  check: "3px"
  circle: "50%"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  xxl: "24px"
components:
  button-filled:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.button}"
    padding: "0 22px 0 18px"
    height: "40px"
  button-filled-sm:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.label}"
    rounded: "{rounded.field}"
    padding: "0 12px"
    height: "32px"
  button-tonal:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
    typography: "{typography.body}"
    rounded: "{rounded.button}"
    padding: "0 18px"
    height: "40px"
  button-outlined:
    textColor: "{colors.primary-text}"
    typography: "{typography.body}"
    rounded: "{rounded.button}"
    padding: "0 18px"
    height: "40px"
  button-text:
    textColor: "{colors.primary-text}"
    typography: "{typography.body}"
    rounded: "{rounded.button}"
    padding: "0 12px"
    height: "40px"
  button-text-error:
    textColor: "{colors.error}"
  button-disabled:
    backgroundColor: "rgba(127,127,127,.14)"
    textColor: "rgba(127,127,127,.7)"
  icon-button:
    textColor: "{colors.on-surface-variant}"
    rounded: "{rounded.circle}"
    size: "36px"
  icon-button-selected:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
  search-field:
    backgroundColor: "{colors.surface-high}"
    textColor: "{colors.on-surface-variant}"
    typography: "{typography.body}"
    rounded: "22px"
    padding: "0 16px"
    height: "44px"
  nav-segmented:
    backgroundColor: "{colors.surface-container}"
    rounded: "{rounded.button}"
    padding: "4px"
    height: "40px"
  nav-segmented-selected:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
    typography: "{typography.group-label}"
    rounded: "{rounded.field}"
    padding: "0 14px"
    height: "32px"
  filter-chip:
    textColor: "{colors.on-surface-variant}"
    typography: "{typography.label}"
    rounded: "{rounded.chip}"
    padding: "0 12px"
    height: "32px"
  filter-chip-selected:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
  tag-chip:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label}"
    rounded: "{rounded.chip}"
    padding: "0 10px"
    height: "30px"
  tag-chip-hit:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
  wall-tile:
    rounded: "{rounded.tile}"
    height: "150px"
  copy-pill:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.label}"
    rounded: "{rounded.field}"
    padding: "0 12px 0 10px"
    height: "32px"
  done-badge:
    backgroundColor: "{colors.success}"
    textColor: "{colors.on-primary}"
    rounded: "{rounded.circle}"
    size: "26px"
  text-field:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label-large}"
    rounded: "{rounded.field}"
    padding: "10px 14px"
  settings-group:
    backgroundColor: "{colors.surface-low}"
    rounded: "{rounded.card}"
    padding: "14px 16px 8px"
  detail-panel:
    backgroundColor: "{colors.surface-low}"
    padding: "16px 18px"
    width: "340px"
  selection-bar:
    backgroundColor: "{colors.primary-container}"
    textColor: "{colors.on-primary-container}"
    rounded: "{rounded.card}"
    padding: "0 6px"
    height: "48px"
  dialog:
    backgroundColor: "{colors.surface-high}"
    rounded: "{rounded.dialog}"
    padding: "24px"
  quick-panel:
    backgroundColor: "{colors.surface-high}"
    rounded: "8px"  # Windows 11 的系統圓角（DWMWCP_ROUND），不是 rounded.dialog；Windows 10 直角
    padding: "16px"
    width: "580px"
    height: "470px"
  popover:
    backgroundColor: "{colors.surface-high}"
    rounded: "{rounded.field}"
    padding: "12px"
  menu:
    backgroundColor: "{colors.surface-high}"
    typography: "{typography.label-large}"
    rounded: "{rounded.tile}"
    padding: "6px 0"
  snackbar:
    backgroundColor: "{colors.inverse-surface}"
    textColor: "{colors.inverse-on-surface}"
    typography: "{typography.label-large}"
    rounded: "{rounded.tile}"
    padding: "12px 16px"
  switch:
    backgroundColor: "{colors.primary}"
    rounded: "{rounded.field}"
    width: "52px"
    height: "32px"
  android-search-bar:
    backgroundColor: "{colors.surface-high}"
    textColor: "{colors.on-surface-variant}"
    typography: "{typography.body}"
    rounded: "26px"
    padding: "0 16px"
    height: "52px"
  android-navigation-bar:
    backgroundColor: "{colors.surface-container}"
    height: "80px"
  android-navigation-pill-selected:
    backgroundColor: "{colors.secondary-container}"
    textColor: "{colors.on-secondary-container}"
    rounded: "{rounded.field}"
    width: "64px"
    height: "32px"
  android-fab:
    backgroundColor: "{colors.primary-container}"
    textColor: "{colors.on-primary-container}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.field}"
    padding: "0 18px 0 16px"
    height: "56px"
  bottom-sheet:
    backgroundColor: "{colors.surface-low}"
    rounded: "28px 28px 0 0"
    padding: "10px 20px 26px"
  editor-surface:
    backgroundColor: "{colors.editor-bg}"
    textColor: "{colors.on-surface-dark}"
  editor-tool-button:
    backgroundColor: "{colors.editor-tool}"
    textColor: "{colors.on-primary}"
    rounded: "{rounded.circle}"
    size: "44px"
  editor-tool-button-on:
    backgroundColor: "#FFFFFF"
    textColor: "{colors.surface-dark}"
  editor-pill:
    backgroundColor: "{colors.editor-tool}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body-strong}"
    rounded: "22px"
    padding: "0 20px"
    height: "44px"
  editor-pill-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body-strong}"
    rounded: "22px"
    padding: "0 20px"
    height: "44px"
  editor-option-pill:
    backgroundColor: "{colors.editor-tool}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body}"
    rounded: "18px"
    padding: "0 16px"
    height: "36px"
  editor-option-pill-on:
    backgroundColor: "#FFFFFF"
    textColor: "{colors.surface-dark}"
  editor-sheet:
    backgroundColor: "{colors.editor-sheet}"
    rounded: "{rounded.dialog}"
    padding: "24px"
  editor-float-menu:
    backgroundColor: "{colors.editor-float}"
    typography: "{typography.label}"
    rounded: "{rounded.tile}"
    padding: "4px"
---

# Design System: 梗圖庫

> 衍生自 `..\VPN快速傳檔工具\DESIGN.md`（同一位使用者的 VPN快傳）。共用同一顆種子藍、同一套 tonal surface 色階、同一套圓角與字型；本檔只記錄梗圖庫實際做出來的樣子，出處是 `mockup\shared.css` 與 `mockup\src\desktop.html`、`editor.html`、`android.html`、`sprite.svg`（截圖在 `mockup\畫面\`）。沿用與新增的對照在〈Overview〉最後。

## Overview

**Creative North Star: "圖是主角，介面是淡色的框"**

梗圖庫的畫面幾乎全是圖。主視窗由上到下只有三樣介面：佔滿寬度的搜尋框與三段導覽、一排標籤 chip、其餘全部是圖牆。圖牆是等高列排版，圖與圖之間不加框、不加卡片底，介面元素一律是 `surface` 到 `surface-high` 的淡色，讓縮圖本身的顏色成為畫面唯一的飽和色塊。主要動作「複製」不放在工具列，而是滑鼠滑過哪一張，哪一張的右下角就浮出一顆種子藍膠囊；按下後縮圖右上角出現 success 打勾。

這套系統是 VPN快傳 家族的成員：Material 3 tonal palette、膠囊按鈕、24px 卡片、28px 對話框、10px chip、Microsoft JhengHei UI 兩種字重、24 格線條圖示，桌面 egui 自己畫、Android 用 Compose Material 3 元件。它跟 VPN快傳 最大的不同在兩處：一是主角從「裝置頭像外那一圈」換成「圖牆上那一張」，簽名互動從環換成浮出的複製膠囊與打勾；二是多了一個**固定深色**的 IG 式編輯器，它不跟隨系統深淺色，用自己的一組近黑色與白色半透明圓鈕，只有主要動作仍是種子藍。

密度是「看圖優先」的：圖牆間距 8px、圖角 12px，面板與工具都退到邊上。深淺色兩套都完整，跟隨系統；深色是看圖時的建議，不是強制。

**Key Characteristics:**
- 單一藍色相（#3B6FD8 系），帶藍調的近白／近黑 surface 色階，靜止的面不帶陰影。
- 淺色模式的藍色文字一律用 `primary-text`（#2F5FC9），填色才用 `primary`。
- 圖牆：等高列、間距 8、圖角 12，圖之間沒有框，介面不壓在圖上（hover 時的複製膠囊與收藏鈕除外）。
- 簽名：hover 浮出複製膠囊；複製後右上角 success 打勾。
- 編輯器固定深色（#0E0F13），工具是白色半透明圓鈕，選中時反白；主要動作「另存新圖」是種子藍膠囊，每個編輯畫面同位置同名稱。
- 24 格線條圖示（`sprite.svg`，筆寬 1.8，圓角端點），不用 Unicode 符號或表情字。

**沿用 VPN快傳（值與規則不變）：** 種子藍 `primary`、`primary-container`、`secondary-container`、`tertiary`、整套 `surface` 色階、`outline`／`outline-variant`、`inverse-surface`、`success`／`error` 與它們的深色版、App 圖示的藍→青漸層（`icon-teal`）、JhengHei UI 兩種字重、28／24／16／12／10 的圓角階、對話框與 snackbar 的樣式、52×32 開關、每畫面一顆 filled、靜止不帶陰影、狀態色不當裝飾。

**梗圖庫新增或改變：**
- `primary-text`（#2F5FC9）：淺色模式的藍字專用色。VPN快傳 把同一個 hex 當 Android 固定配色的 primary；這裡改當桌面淺色的文字藍，因為 #3B6FD8 在 #F8F9FF 上只有 4.49:1，不到 4.5:1，#2F5FC9 是 5.55:1。深色模式 `primary-text` 等於 `primary-dark`。
- 補齊的 Material 角色：`on-tertiary-container`、`on-error-container`、`inverse-primary`（淺／深）、完整的深色 surface 色階與深色 `tertiary`、`error-container-dark`、`scrim`。
- `checker`（淺 #E9EBF1／深 #24272C）：圖的透明區域顯示的棋盤格。
- `favorite`／`favorite-stroke`：收藏星號點亮時的金色，只用在縮圖右上角的收藏鈕。
- 編輯器的一組固定深色：`editor-bg`、`editor-bar`、`editor-sheet`、`editor-float`、`editor-muted`、`editor-tool`、`editor-dim`。
- 圖牆、複製膠囊、完成打勾、多選勾、選取列、快速面板、詳細面板、標籤 chip 命中態、三欄設定群組（借淨機Sweep 選項頁的分組方式）。
- 圓角 `tile` 從 VPN快傳 的 8px 縮圖改成 12px 圖牆磚；按鈕高 40 時圓角 20（膠囊＝高度的一半）。

**不屬於產品的草圖素材（不要做進程式）：** `shared.css` 的〈假梗圖〉一節（`.m`、`.face`、`.cat`、`.g1`～`.g9` 漸層、`.badge-gif` 以外的假圖本體）只是代替真梗圖的產生器圖，圖牆上真正顯示的是使用者的圖；草圖外框（`body` 的 #d9dce3 底、`.frame`、`.caption`、`.phone` 的手機外殼）、模擬的 Windows 桌面、工作列、系統通知與檔案總管右鍵選單（`.desk`、`.taskbar`、`.toast`、`.ctx`，那是 Windows 自己畫的）、模擬的手機鍵盤（`.ime`、`.kb`）也都不是產品元件。

## Colors

一個明亮藍色相撐起整個介面，surface 是帶藍調的近白／近黑，綠只表示「完成」、紅只表示「失敗或刪除」，畫面上其餘的顏色都來自使用者的圖。

### Primary
- **明亮藍（Seed Blue）**（`primary`；深色 `primary-dark`）：filled 按鈕、hover 浮出的複製膠囊、搜尋框文字游標、選中縮圖的 3px 外框、多選勾的實心底、開關軌道、滑桿、進度條、編輯器的對齊參考線與「另存新圖」膠囊。只當填色與非文字的指示，淺色模式不拿來寫字。
- **文字藍**（`primary-text`）：淺色模式所有藍色的字：text 與 outlined 按鈕、設定群組標題、表單欄位標題、Android 清單分組標題、詳細面板的連結、「還原」、「＋新增標籤」。
- **淡藍容器**（`primary-container`／`on-primary-container`；深色 `primary-container-dark`）：多選時的選取列、OCR 文字裡命中搜尋字的底、Android 的 FAB 與帳號頭像、空狀態的步驟編號、拼圖版型的選中格。
- **反相藍**（`inverse-primary`；深色 `inverse-primary-dark`）：snackbar 上的動作字。淺色模式（#B1C5FF 在 #2E3036 上）是 7.73:1；深色模式用 `primary-text` 同一個藍（#2F5FC9 在淺色條 #E2E2E9 上 4.52:1）；編輯器提示條的動作字也用它。不要用種子藍 #3B6FD8，它在這個底上只有 3.66:1。

### Secondary
- **藍灰容器**（`secondary-container`／`on-secondary-container`；深色 `secondary-container-dark`）：所有「選中但不是主要動作」的狀態：三段導覽的選中段、篩選 chip 選中、標籤 chip 命中搜尋、選中的圖示按鈕、Android NavigationBar 的選中膠囊、tonal 按鈕、進度條與滑桿的軌道、空狀態的大圓圖示底。

### Tertiary
- **青**（`tertiary`；深色 `tertiary-dark`，容器 `tertiary-container`／`on-tertiary-container`）：只用在提醒帶（`warnband`，例如「圖裡的字還不能搜：這台 Windows 沒裝繁體中文的文字辨識」），不當裝飾。
- **圖示青**（`icon-teal`）：只存在於 App 圖示的漸層終點（#3B6FD8 → #14A3B8 斜向），介面裡不用。

### Neutral
- **藍調近白／近黑**（`surface`；深色 `surface-dark`）：視窗底、圖牆底、文字框與標籤 chip 的底。
- **surface 色階**（`surface-low` → `surface-container` → `surface-high` → `surface-highest`，各有深色版）：詳細面板、設定群組卡、匯入列、Android 底部表單用 `surface-low`；視窗標題列、三段導覽軌道、OCR 文字框、Android NavigationBar 用 `surface-container`；搜尋框、對話框、快速面板、popover、選單用 `surface-high`；未開的開關與透明區棋盤格的底用 `surface-highest`。
- **墨色**（`on-surface`；深色 `on-surface-dark`）：主要文字。**次要灰**（`on-surface-variant`；深色 `on-surface-variant-dark`）：搜尋提示字、chip 未選中的字、說明小字、圖示按鈕、縮圖下的日期。
- **外框**（`outline`／`outline-variant`）：1px 的 chip、標籤、文字框、快捷鍵框、設定列分隔線用 `outline-variant`；outlined 按鈕、未開開關、拖放區虛線、PIN 格用 `outline`。
- **反相**（`inverse-surface`／`inverse-on-surface`）：snackbar。
- **遮罩**（`scrim`；深色 `scrim-dark`）：對話框後面。
- **棋盤格**（`checker`；深色 `checker-dark`）：圖的透明區域，與 `surface-highest` 交錯成 20px（手機 16px）的格。

### Status
- **完成綠**（`success`；深色 `success-dark`）：複製後的打勾徽章、已配對裝置的在線點、「已同步」狀態 chip。
- **錯誤紅**（`error`、`error-container`／`on-error-container`；深色 `error-dark`、`error-container-dark`）：刪除類的 text 按鈕、錯誤列（`errrow`）、配對失敗頭像外環、編輯器垃圾桶被拖到時。
- **收藏金**（`favorite`／`favorite-stroke`）：只有點亮的收藏星號（白底圓鈕上的金色星），其他地方不用。

### Editor（固定深色，不跟隨系統）
- **編輯器底**（`editor-bg`）：整個編輯畫面的底，也是選中色點外圈的間隔色。
- **編輯器列**（`editor-bar`）：視窗標題列、拼圖時下方的縮圖托盤。
- **編輯器面板**（`editor-sheet`）：拼圖版型面板、另存表單、Android 編輯器底部表單。**浮動選單**（`editor-float`）：選中文字時浮出的小選單。對話框（捨棄修改）用 `surface-high-dark`。
- **編輯器文字**：主要 `on-surface-dark`，次要 `on-surface-variant-dark`，最弱的欄位名與提示 `editor-muted`。
- **工具鈕底**（`editor-tool`，白 12%）：圓鈕、膠囊、字型與比例選項的未選中底；選中時換成純白底、`surface-dark` 字。
- **暗化**（`editor-dim`）：打字時蓋在圖上的半透明黑、裁切框外的遮罩。

### Platform differences
- **桌面（egui）**：淺色與深色各一套寫死的 palette（`theme.rs`），跟著 Windows 深淺色切換；編輯器另有一套不切換的深色 palette。
- **Android（Compose）**：只用 `MaterialTheme.colorScheme` 的角色；Android 12 以上跟桌布動態取色，以下用 #3B6FD8 種子的固定配色。所以 `primary-text` 這個桌面專用角色在 Android 不存在：藍字用 `colorScheme.primary`（M3 的 primary 本來就是過對比的文字色）。編輯器在 Android 也是固定深色，用自己的 `darkColorScheme` 包住編輯器畫面，不跟動態配色。

### Named Rules
**The One Hue Rule.** 介面只有一個主色相（種子藍）。青只出現在提醒帶與 App 圖示，金只出現在點亮的收藏星號；其餘的顏色都屬於圖。

**The Blue Text Rule.** 淺色模式的藍字一律 `primary-text`（#2F5FC9），`primary`（#3B6FD8）只給填色、外框、游標與參考線。檢查方法：任何藍色文字在 `surface` 上要過 4.5:1。

**The Status Is Not Decoration Rule.** 綠只表示完成／在線，紅只表示失敗或刪除。狀態色不拿來裝飾標題、分隔或背景。

## Typography

**Body Font（桌面）:** Microsoft JhengHei UI（系統 `msjh.ttc`），粗體用 `msjhbd.ttc`；讀不到時退到 Microsoft JhengHei。
**Body Font（Android）:** 系統預設字型，Material 3 預設字級，不自訂 `Typography`。
**Meme Text Font:** 加在圖上的字（`meme-text`）是圖的內容，不是介面。草圖用 JhengHei 900 示意；實作時由 `render.rs` 用開源粗體字型畫（PLAN.md M9 計畫，尚未做出來），樣式是白字＋黑色描邊。

**Character:** 平台自己的 UI 字型，安靜、好讀，沒有展示字型；層級只靠字級與粗細。

### Hierarchy（桌面，px）
- **Headline**（bold, 22）：對話框標題（「這張跟庫裡的一張很像」「要捨棄這次的修改嗎？」）、另存表單標題（「另存成新的一張」）。
- **App name**（bold, 18）：主視窗左上的產品名稱。
- **Title**（bold, 16）：面板與區塊標題。
- **Body strong**（bold, 15）：詳細面板標題列、編輯器的膠囊按鈕字、Android FAB。
- **Body**（regular, 15）：搜尋框、按鈕、一般文字。
- **Group label**（bold, 14）：設定群組標題（`primary-text`）、導覽選中段。
- **Label large**（regular, 14）：選單項目、導覽未選中段、設定列標題、對話框內文。
- **Label**（regular, 13）：chip、標籤、OCR 文字、提示列、小按鈕。
- **Caption**（regular, 12）：縮圖下的日期、設定列說明、詳細資料（尺寸、來源、加入時間）、快捷鍵框。
- **Badge**（bold, 11）：縮圖左下的「GIF」徽章。
- **PIN**（bold, 34, 字距 6px, 等寬數字）：配對碼。數字欄（縮放比、滑桿值、GIF 格數）都用等寬數字。

### Android 對應
Compose 預設字級：TopAppBar 標題 `titleLarge`（草圖 20px），清單項目 `bodyLarge`（16px），清單副標 `bodyMedium`，清單分組標題 `titleSmall` 配 `colorScheme.primary`，對話框標題 `headlineSmall`（regular，草圖 `.alert h2` 為 22px 400），按鈕 `labelLarge`。

### Named Rules
**The Two Weights Rule.** 介面只有 regular 與 bold（egui 沒有字重，粗體是另一個字型檔）。900 只屬於圖上的字（`meme-text`），不用在介面。

**The Platform Voice Rule.** 桌面用系統 JhengHei UI、Android 用系統字型，介面不打包網頁字型或展示字型；只有編輯器加在圖上的字才用打包的開源字型。

## Layout

**桌面主視窗（egui）**：草圖視窗 1180×740。由上到下：36px 標題列（`surface-container`）→ 頂列（左右 20px、上 14 下 10 內距，間距 16）放產品名、彈性寬度的 44px 搜尋框（右端顯示快捷鍵）、三段導覽（圖牆／最近／設定）→ 一排 32px chip（篩選、標籤、排序，中間用 22px 高的 1px 直線分隔）→ 其餘全部是圖牆。選一張圖時右側滑出 340px 的詳細面板（`surface-low`，只有左上角 24px 圓角，貼齊右緣與底緣）。

**圖牆**：等高列排版（justified rows），列高 150px，每張依原圖長寬比決定寬度（`flex-basis` = 比例 × 150），最後一列不拉伸；間距 8px，左右 20px、下 20px 留白。圖角 12px，圖之間沒有框、沒有底。「最近」頁依日期分組，組標題是 13px bold `on-surface-variant`；回收區的縮圖降到 72% 不透明、70% 飽和度，下方 28px 一行寫日期與「還原」。

**快速面板**：全域快捷鍵叫出的浮動面板，580×470、16px 內距。視窗就是面板（不再比面板大一圈、留透明邊畫陰影），圓角與陰影由系統（DWM）畫：Windows 11 是系統的 8px 圓角、沒有邊框線，Windows 10 是直角加系統陰影（2026-12-07 quick-fix：使用者看到面板外有一圈透明的框）。版面：上面 48px 搜尋框（`surface` 底、2px primary 框，表示已聚焦），下面是跟圖牆同一種等高列（列高 120、間距 8、圖角 12，照圖的比例排、不裁圖也不加底框，2026-12-07 no-crop 從草圖的 4 欄 118px 方格改來，因為方格會切掉字幕），最下面一行快捷鍵提示。它是同一套元件的縮小版。

**設定頁**：三欄等寬群組卡（間距 12），每張卡是 `surface-low`、24px 圓角，列與列之間 1px `outline-variant` 分隔、最小列高 52px。

**空狀態**：沒有圖時中間是 780×360 的淡色拖放區（`surface-low`、28px 圓角、1.5px `outline` 虛線），中間三張疊起來的圖示卡，下面一排三個提示（Ctrl+V、拖放、右鍵）。搜不到時是 64px 的 `secondary-container` 圓圖示＋「沒有符合的圖」＋text 按鈕「清除篩選」。

**Android 手機（Compose）**：草圖 360dp 寬。上方 TopAppBar（56dp）或 52dp 的圓形搜尋列（左右 14、右端 32dp 頭像），下面一排 chip（左右 14），圖牆是兩欄錯落（`LazyVerticalStaggeredGrid`，間距 8、左右 14），縮圖角 12；搜尋結果是三欄 104dp 方格（間距 6），圖下方以半透明黑條顯示命中的那行字。底部 80dp NavigationBar（圖牆／最近／設定），選中膠囊 64×32。新增圖片用 56dp 的 FAB（`primary-container`、16dp 圓角），停在 NavigationBar 上方 16dp。詳細頁的動作列是兩顆等寬按鈕。

**編輯器（桌面）**：跟主視窗同一個視窗大小，整片 `editor-bg`。圖置中放大（6px 圓角、帶深陰影）；四角放控制：左上關閉、上方中間復原／重做（文字模式時換成樣式／對齊等）、右側直排一列 44px 圓鈕工具（距右 24、上 96，間距 14，每顆左邊帶半透明黑底的文字標籤）、左下提示膠囊（「按住空白鍵看原圖」）、右下固定「複製」＋「另存新圖」。四邊的控制都距邊緣 20px、上下 18px。加字時左側是 300px 高的直向大小滑桿，下方中間一排字型膠囊、最下面一排 30px 顏色圓點（最後一顆是滴管）。裁切時下方是 420px 寬的旋轉刻度盤與比例膠囊。拼圖時左上是 2 欄版型面板、下方是 150px 高的縮圖托盤。

**編輯器（Android）**：上方 60dp 列（關閉、復原、重做、右側完成），中間圖，右側直排 44dp 圓鈕；底部 76dp 列放「複製」（flex 1）＋「另存新圖」（flex 1.4）兩顆 48dp 膠囊。打字時系統鍵盤頂上，上方是字型膠囊與顏色點兩排。

**間距節奏**：4／8／12／16／20／24。元件內圖示與字間隔 6–8，同類元件之間 8，區塊之間 12–16，視窗左右 20；chip 與標籤之間 6–8。

### Named Rules
**The Wall Owns The Window Rule.** 主視窗裡除了頂列與一排 chip，其餘空間都是圖牆；新功能放進詳細面板、選單或設定，不在圖牆上方再疊一列。

**The Same Spot Rule.** 編輯器每個畫面的「複製」與「另存新圖」都在右下角同位置、同名稱（Android 在底部列）；關閉永遠在左上。

## Elevation & Depth

靜止的面是平的，層次靠 surface 色階。陰影只給浮在其他東西之上的元素，全部是柔和的黑色擴散，沒有硬邊位移陰影。編輯器例外地讓圖本身帶一層深陰影，把圖從近黑的底上浮起來。

### Shadow Vocabulary
- **視窗**（`0 8px 28px rgba(0,0,0,.16)`）：主視窗（由系統畫，草圖示意）。
- **對話框**（`0 8px 28px rgba(0,0,0,.28)`；Android AlertDialog `.3`）：相似圖對話框、Android 對話框。快速面板的陰影改由系統畫（同主視窗），不用這組。
- **Popup**（`0 4px 16px rgba(0,0,0,.22)`）：選單、popover。
- **Snackbar**（`0 3px 12px rgba(0,0,0,.25)`）：底部提示條。
- **FAB**（`0 3px 8px rgba(0,0,0,.2)`）：Android 的新增鈕。
- **Hover 複製膠囊**（`0 1px 4px rgba(0,0,0,.25)`）：浮在圖上時才有，讓它從任何顏色的圖上分得開。
- **編輯器的圖**（`0 8px 40px rgba(0,0,0,.5)`）：編輯畫布上的圖與拼圖底板。編輯器的面板與浮動選單用 `0 4px 16px rgba(0,0,0,.4)`、另存表單 `0 8px 28px rgba(0,0,0,.5)`。

### Named Rules
**The Tonal Not Shadow Rule.** 圖牆、詳細面板、設定群組卡、選取列、搜尋框在靜止時不帶陰影；要分層就換一階 surface 色。陰影只屬於浮層（對話框、快速面板、popup、snackbar、FAB）與浮在圖上的控制。

## Shapes

形狀語言沿用家族的三種輪廓，加上圖牆磚：
- **正圓**：圖示按鈕（36px）、編輯器圓鈕（44px，小號 36px）、縮圖上的收藏鈕（28px）、完成打勾（26px）、多選勾（24px）、顏色圓點、開關圓點、裝置頭像。
- **膠囊（高度的一半）**：所有按鈕（40→20、32→16、44→22、48→24）、搜尋框（44→22，Android 52→26）、三段導覽、開關、選取列（48→24）、NavigationBar 選中段、編輯器的字型與比例選項。
- **大圓角方塊**：對話框、另存表單、底部表單上緣 28（快速面板用系統圓角，見〈快速面板〉）；設定群組卡與詳細面板左上角 24；匯入列與相似圖比較框 20；文字框、popover、大圖預覽、FAB、提醒帶與錯誤列 16；圖牆磚、選單、snackbar、OCR 文字框 12；chip、標籤、拼圖版型格 10；快捷鍵框 6；勾選框 3。

邊框只有 1px `outline-variant`（chip、標籤、文字框、快捷鍵框、分隔線）；聚焦時換成 2px `primary`。選中的縮圖用 3px `primary` 外框、外移 2px；多選中的縮圖改成往內 3px 外框＋18% 的藍色蓋色。虛線只表示「可以放東西進來」或「新增」（拖放區、拖曳中的落點、＋新增標籤、拼圖空格）。

圖示：`sprite.svg` 的 24 格線條圖示（共 70 個 symbol），筆寬 1.8、圓角端點與接點，預設 20px，按鈕內 18px，chip 與小鈕內 16px，標籤內 14px。App 圖示是原創的：#3B6FD8 → #14A3B8 斜向漸層的圓角方塊，中間白色的圖框與底邊弧線。

### Named Rules
**The Three Silhouettes Rule.** 新元件只能是正圓、膠囊或大圓角方塊（10px 以上）；不做直角或小圓角的卡片與按鈕。圖牆磚固定 12px。

## Components

### Buttons
膠囊、扎實、帶 Material 狀態層。
- **Shape:** 膠囊，一般高 40px（圓角 20），小號 32px（圓角 16）。
- **Filled:** `primary` 底、`on-primary` 字；有圖示時左 18、右 22，18px 圖示＋8px 間隔；無圖示時左右 22。每個畫面只有一顆。
- **Tonal:** `secondary-container` 底（「編輯」「加標籤」「匯入資料夾」這類次要動作）。
- **Outlined / Text:** 透明底、`primary-text` 字；outlined 加 1px `outline` 框；text 左右 12，用在取消、清除篩選、還原；刪除類的 text 按鈕字換 `error`。
- **Disabled:** 中性灰 14% 底、70% 灰字。
- **Icon button:** 36px 圓、`on-surface-variant`；hover 時 14% 的中性灰圓底；選中時 `secondary-container` 底；不可用時 38% 不透明。Android TopAppBar 上是 48dp、圖示 22。

### Navigation
- **桌面三段導覽：** 軌道 `surface-container`、40px 高、4px 內距；選中段 `secondary-container` 32px 高、bold；每段 18px 圖示＋14px 字。設定頁內的子分頁用同一個樣式。
- **Android：** NavigationBar（`surface-container`，80dp），選中膠囊 64×32 `secondary-container`、標籤 12px bold；都是 Material 3 預設元件。

### Search
- **桌面：** 44px 膠囊、`surface-high` 底、16px 左右內距、20px 搜尋圖示、15px 字；打字時游標是 2×20px 的 `primary` 直線，右端是快捷鍵框（`kbd`：1px `outline-variant` 框、6px 圓角、12px 字、`surface` 底）。
- **快速面板內：** 48px 高，`surface` 底＋2px `primary` 框（已聚焦）。
- **Android：** 52dp 膠囊 `surface-high`，右端 32dp 頭像。

### Chips
- **篩選 chip：** 32px 高、10px 圓角、1px `outline-variant` 框、13px `on-surface-variant` 字、16px 圖示；選中時 `secondary-container` 底、無框、bold。下拉型（排序）不帶框。
- **標籤 chip：** 30px 高、10px 圓角、`surface` 底＋1px `outline-variant` 框、14px 圖示；命中搜尋時 `secondary-container` 底；「＋新增」是虛線框＋`primary-text` 字。
- **狀態 chip：** 22px 高、10px 圓角、12px 字；成功是淡綠底綠字，資訊是 `secondary-container`。

### Wall Tile（簽名元件）
圖牆上的一張圖。磚本身沒有框也沒有底，只有 12px 圓角裁切。
- **Hover：** 右下角浮出 32px 的複製膠囊（`primary` 底、13px bold 字、16px 圖示，左右 10／12，帶 hover 陰影）；左下角浮出 32px 半透明黑（45%）圓形編輯鈕；右上角是 28px 收藏鈕（35% 黑底白星；點亮時白底、`favorite` 星）。
- **選中：** 3px `primary` 外框、外移 2px，右側打開詳細面板。
- **複製完成：** 右上角 26px `success` 圓＋白色打勾，外圈 2px `surface` 描邊；1.2 秒後淡出。
- **多選：** 左上角 24px 圓形勾（未選：2px 白框＋25% 黑底；選中：`primary` 實心＋白勾）；選中的磚內縮 3px `primary` 框＋18% 藍色蓋色。上方換成 48px 的選取列（`primary-container` 膠囊），列上放「全選」「加標籤」「刪除」小按鈕（`surface` 底；目前作用中的那顆 `secondary-container` 底加 2px `primary` 內框；刪除是 `error` 字）。
- **徽章：** GIF 在左下角放 11px bold 白字、60% 黑底、6px 圓角的「GIF」；Android 只存在電腦上的圖在左上角放 24px 半透明黑圓＋雲朵圖示。

### Detail Panel
340px 寬、`surface-low`、只有左上角 24px 圓角，16／18 內距、間距 12。由上到下：標題列（15px bold＋關閉鈕）、176px 高的大圖（16px 圓角）、OCR 文字框（`surface-container`、12px 圓角、13px 字、命中字用 `primary-container` 底標出）、標籤 chip、詳細資料（12px 兩欄）、動作按鈕（一顆 filled「複製」＋tonal「編輯」等）。

### Cards / Containers
- **設定群組卡：** `surface-low`、24px 圓角、內距 14／16／8；群組標題 14px bold `primary-text`；每列最小 52px、上緣 1px `outline-variant`（第一列除外），列內是主字 14px＋說明 12px，右側放開關或小按鈕。
- **提醒帶：** `tertiary-container` 底、16px 圓角、13px 字、左側圖示。**錯誤列：** `error-container` 底，其餘同提醒帶。
- **Shadow Strategy:** 無（見 Elevation）。

### Inputs / Fields
- **文字框：** `surface` 底、1px `outline-variant` 框、16px 圓角、內距 10／14、14px 字；欄位標題 13px bold `primary-text`、與欄位間距 8。
- **Focus：** 框變 2px `primary`（內距同時少 1px，外形不跳動）。
- **開關：** 52×32 膠囊；開：`primary` 軌道、24px `on-primary` 圓點；關：`surface-highest` 底＋2px `outline` 框、16px `outline` 圓點。Android 用 Material 3 `Switch`。
- **勾選框／單選鈕：** 18px（3px 圓角）／20px 圓，未選 2px `on-surface-variant` 框，選中 `primary`。
- **滑桿：** 4px 軌道（`secondary-container`）、`primary` 進度與 20px 圓點。
- **PIN：** 每格 40×52、12px 圓角、1px `outline` 框，目前格 2px `primary`，24px bold 數字。

### Dialog / Popup / Snackbar
- **對話框：** `surface-high`、28px 圓角、24px 內距、間距 16，標題 22px bold；後面 `scrim` 遮罩。Android 用 `AlertDialog`。
- **Popover：** `surface-high`、16px 圓角、12px 內距；列高 40、10px 圓角，滑過的列是 10% 的藍色底。
- **選單：** `surface-high`、12px 圓角、上下 6px；項目 40px 高、左右 14、14px 字、右端快捷鍵框；滑過的項目是 12% 中性灰底；分隔線 1px `outline-variant`。
- **Snackbar：** `inverse-surface` 底、12px 圓角、內距 12／16、14px 字，動作字 bold `inverse-primary`；距底 22px 置中。編輯器裡的 snackbar 是反相的淺色條（`on-surface-dark` 底、`inverse-surface` 字，動作字見〈Colors〉反相藍的對比說明），失敗時換 `error-container` 底、`on-error-container` 字。
- **Android 底部表單：** `surface-low`、上緣 28dp 圓角、32×4 的拖曳把手。

### IG-style Editor（簽名元件）
固定深色的編輯器，互動借 IG 限時動態編輯器，名稱、圖示與漸層配色不借。
- **底與層：** `editor-bg` 全畫面；圖置中放大、6px 圓角、帶深陰影；圖的透明區顯示棋盤格。
- **工具圓鈕：** 44px 圓、`editor-tool` 底、白色 22px 圖示；選中時白底、`surface-dark` 圖示；不可用時 35% 不透明。桌面右側直排、每顆左邊有 14px 字的標籤（55% 黑底、8px 圓角）；Android 右側直排 44dp。文字工具的圖示是粗體「Aa」。
- **膠囊按鈕：** 44px 高（Android 48dp）、22px 圓角、15px bold 字。主要動作「另存新圖」是 `primary` 底白字＋右箭頭；「複製」是 `editor-tool` 底白字；完成類（「完成」）是白底 `surface-dark` 字。
- **選項列：** 字型、比例、模式切換都是 36px 膠囊（`editor-tool` 底，選中白底黑字＋bold）；顏色是一排 30px 圓點（2px 白框，選中的放大到 34px 並加一圈 `editor-bg` 間隔＋白環），最後一顆是滴管。
- **文字：** 打字時圖上蓋 `editor-dim`，字以 `meme-text` 樣式直接打在圖上，游標是 3px `primary`；左側直向大小滑桿（上寬下窄的三角軌道、24px 白圓點、旁邊顯示數值）。選中文字是 1.5px 白框、6px 圓角，四角是白色圓把手（左上刪除叉、右下縮放旋轉），上方浮出 `editor-float` 小選單。拖動時經過中線出現 `primary` 參考線並吸附；拖到底部中間的 64px 垃圾桶圈（2px 白 60% 框），放開前垃圾桶變 `error` 實心並放大。
- **裁切：** 2px 白框＋三分線（白 50%）、四角 4px 粗的 L 形把手，框外 `editor-dim`；下方是旋轉刻度盤（`primary` 指針、等寬數字角度）與比例膠囊。
- **拼圖：** 白底板＋可調的間距，選中的格 3px `primary` 外框；空格是 `checker` 底＋2px 虛線＋`primary` 圓鈕「加圖」；版型面板是 2 欄 52px 的縮圖格（選中白框）；下方托盤列出可選的圖，已用過的降到 40%，已放入的右上角掛 `primary` 編號圓點。
- **去掉原本的字：** OCR 偵測到的每行字畫一個 6px 圓角框；選中的是 2px `primary` 框＋30% 藍色蓋色與左上角的 `primary` 勾，未選是白色虛線框；處理中按鈕上是白色進度環。
- **GIF：** 底部是影格條（56px 高、10px 圓角），選取範圍是 3px 白框、範圍外 55% 暗化，播放位置是 3px `primary` 直線。
- **看原圖：** 按住空白鍵（手機長按畫布）時暫時顯示原圖，左上角掛「原圖」標籤（65% 黑底膠囊）。
- **另存：** 720px 寬的 `editor-sheet`、28px 圓角，左邊預覽、右邊欄位列（每列 44px、上緣白 8% 分隔、欄位名 13px `editor-muted`），標籤用深色版的標籤 chip（白 25% 框，新增鈕是 `primary-dark` 字），開關是深色版（`primary-dark` 軌道、`on-primary-dark` 圓點）。
- **捨棄修改：** `surface-high-dark` 對話框（460px 寬），按鈕跟一般對話框一樣。

### Named Rules
**The Copy Lives On The Image Rule.** 「複製」是梗圖庫的主要動作，出現在滑過的那張圖右下角（快速面板與鍵盤則是 Enter）。新畫面不再另加一顆工具列上的複製鍵。

**The One Filled Button Rule.** 一個畫面只有一顆 `primary` 實心按鈕。主畫面是 hover 的複製膠囊、詳細面板是「複製」、編輯器是「另存新圖」；其他動作用 tonal、text 或編輯器的半透明膠囊。

**The Original Is Sacred Rule.** 編輯器的出口永遠是「另存新圖」，沒有「儲存」或「覆蓋」；關閉時有未存的修改就問「要捨棄這次的修改嗎？」。

**The Calm Motion Rule.** 動畫走標準 easing、200–300ms；複製打勾 1.2 秒後淡出。系統「移除動畫」時，打勾改成直接出現再直接消失，垃圾桶不放大只變色。

## Do's and Don'ts

### Do:
- **Do** 桌面只用 `theme.rs` 當下深淺色那一套色，編輯器用自己的固定深色；Android 主畫面只用 `MaterialTheme.colorScheme` 角色，編輯器包在自己的深色 scheme 裡。
- **Do** 淺色模式的藍字用 `primary-text`（#2F5FC9），`primary` 只給填色與指示。
- **Do** 讓圖牆是等高列（桌面列高 150、間距 8、圖角 12），圖之間不畫框、不加卡片底。
- **Do** 把「複製」放在滑過那張圖的右下角，完成時在右上角給 `success` 打勾、1.2 秒後淡出。
- **Do** 編輯器的「複製」與「另存新圖」每個畫面都在同一個位置、同一個名稱；關閉在左上。
- **Do** 圖的透明區域一律顯示棋盤格（`checker` 與 `surface-highest` 交錯）。
- **Do** 用 `sprite.svg` 的 24 格線條圖示；桌面用 painter 畫、Android 用 vector drawable，筆畫端點圓角。
- **Do** 每個動畫外面包一層減少動態的判斷。

### Don't:
- **Don't** 用「資料夾樹＋檔案清單」的檔案管理器版面，或相簿 App 的時間軸當主畫面。
- **Don't** 在淺色模式把 `primary`（#3B6FD8）當文字色；它在 `surface` 上只有 4.49:1。
- **Don't** 在靜止的圖牆、面板、卡片上加陰影；陰影只屬於浮層與浮在圖上的控制。
- **Don't** 在編輯器借用 Instagram 的名稱、圖示或漸層配色；只借互動方式，主要按鈕仍是種子藍。
- **Don't** 用任何現成的梗圖、表情符號或其他產品的標誌當介面素材；示意圖由產生器畫。
- **Don't** 用 Unicode 符號或表情字當圖示（✕、✓、★ 這類），一律用線條圖示。
- **Don't** 把草圖裡的假梗圖、手機外殼、模擬的 Windows 工作列、通知與右鍵選單、模擬鍵盤當成產品元件做進程式。
- **Don't** 在介面字用 900 或第三種字重；900 只給圖上的字。
