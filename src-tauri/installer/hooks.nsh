; Gives the Tauri installer the look of the app. Included by its template before any page is declared.
; The pictures and fonts come from scripts/installer-art.py.

!include Util.nsh
!include WinMessages.nsh

!define DARZI_GUIDE "https://darzi-sand.vercel.app/docs"

!define DARZI_INK 17142E
!define DARZI_MUTED 56536E
!define DARZI_ULTRAMARINE 3730EB
!define DARZI_MIST E4E4EF
!define DARZI_PAPER F7F7FC
!define DARZI_ON_BLUE E3E2FA
; Windows wants blue, green, red
!define DARZI_ULTRAMARINE_BGR 0xEB3037
!define DARZI_PAPER_BGR 0xFCF7F7
!define DARZI_TRACK_BGR 0xDBC8C9

SetFont "Segoe UI" 9

!define MUI_BGCOLOR ${DARZI_PAPER}
!define MUI_TEXTCOLOR ${DARZI_INK}
!define MUI_HEADERIMAGE_RIGHT
!define MUI_UNICON "${TAURIDIR}\icons\icon.ico"
!define MUI_INSTFILESPAGE_COLORS "${DARZI_INK} ${DARZI_PAPER}"
!define MUI_CUSTOMFUNCTION_GUIINIT DarziStart
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.DarziStart

!define MUI_WELCOMEPAGE_TITLE "Welcome to Darzi"
!define MUI_WELCOMEPAGE_TEXT "Darzi cuts, joins, converts and records video.$\r$\n$\r$\nEverything happens on this PC. There is no account, nothing is uploaded, and your original files are never changed.$\r$\n$\r$\nIt needs about 500 MB of space and no administrator rights."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Darzi goes into the folder below. You can pick another one."
!define MUI_FINISHPAGE_TITLE "Darzi is ready"
!define MUI_FINISHPAGE_TEXT "Drop a video on the window to begin. The guide explains every tab, the keys and what to do if something goes wrong."
!define MUI_FINISHPAGE_RUN_TEXT "Open Darzi now"
!define MUI_FINISHPAGE_LINK "Read the guide in the browser"
!define MUI_FINISHPAGE_LINK_LOCATION "${DARZI_GUIDE}"
!define MUI_FINISHPAGE_LINK_COLOR ${DARZI_ULTRAMARINE}
!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes Darzi from your PC. Your videos and recordings stay where they are."

Var DarziPage
Var DarziControl
Var DarziBodyFont
Var DarziTitleFont
Var DarziPlain

; Every page of the Modern UI calls this macro. Painting after SHOW covers controls that a page adds itself.
!macroundef MUI_PAGE_FUNCTION_CUSTOM
!macro MUI_PAGE_FUNCTION_CUSTOM TYPE
  !ifdef MUI_PAGE_CUSTOMFUNCTION_${TYPE}
    Call "${MUI_PAGE_CUSTOMFUNCTION_${TYPE}}"
    !undef MUI_PAGE_CUSTOMFUNCTION_${TYPE}
  !endif
  !if "${TYPE}" == "SHOW"
    Call ${MUI_PAGE_UNINSTALLER_FUNCPREFIX}DarziPaint
  !endif
!macroend

; The page of Tauri that finds an older version has no SHOW step. Setting the focus is the last thing it does.
!macroundef __NSD_SetFocus
!macro __NSD_SetFocus HWND
  !if "${__FUNCTION__}" == "PageReinstall"
    Call DarziPaint
  !endif
  System::Call "user32::SetFocus(p${HWND})"
!macroend

; Shows a PNG at the exact size of the control. NSIS itself scales pictures without smoothing.
!macro DARZI_PICTURE CONTROL FILE
  System::Store S
  StrCpy $0 ${CONTROL}
  System::Call "*(i, i, i, i)p.r1"
  System::Call "user32::GetClientRect(p r0, p r1)"
  System::Call "*$1(i, i, i.r2, i.r3)"
  System::Free $1
  System::Call "*(i 1, p 0, i 0, i 0)p.r1"
  System::Call "gdiplus::GdiplusStartup(*p.r4, p r1, p 0) i.r5"
  System::Free $1
  ${If} $5 = 0
  ${AndIf} $2 > 0
    System::Call 'gdiplus::GdipCreateBitmapFromFile(w "${FILE}", *p.r6) i.r5'
    ${If} $5 = 0
      ; 0x21808 is 24 bit RGB, 7 the best scaling, 2 the best edges
      System::Call "gdiplus::GdipCreateBitmapFromScan0(i r2, i r3, i 0, i 0x21808, p 0, *p.r7)"
      System::Call "gdiplus::GdipGetImageGraphicsContext(p r7, *p.r8)"
      System::Call "gdiplus::GdipSetInterpolationMode(p r8, i 7)"
      System::Call "gdiplus::GdipSetPixelOffsetMode(p r8, i 2)"
      IntOp $2 $2 + 2
      IntOp $3 $3 + 2
      System::Call "gdiplus::GdipDrawImageRectI(p r8, p r6, i -1, i -1, i r2, i r3)"
      System::Call "gdiplus::GdipCreateHBITMAPFromBitmap(p r7, *p.r9, i 0)"
      SendMessage $0 ${STM_SETIMAGE} ${IMAGE_BITMAP} $9
      System::Call "gdiplus::GdipDeleteGraphics(p r8)"
      System::Call "gdiplus::GdipDisposeImage(p r7)"
      System::Call "gdiplus::GdipDisposeImage(p r6)"
    ${EndIf}
    System::Call "gdiplus::GdiplusShutdown(p r4)"
  ${EndIf}
  System::Store L
!macroend

!macro DARZI_FUNCTIONS UN DOT
  Function ${UN}DarziStart
    ; High contrast colors belong to the user.
    ${If} ${IsHighContrastModeActive}
      StrCpy $DarziPlain 1
      Return
    ${EndIf}

    InitPluginsDir
    File "/oname=$PLUGINSDIR\gloock.ttf" "${TAURIDIR}\installer\gloock.ttf"
    File "/oname=$PLUGINSDIR\grotesk.ttf" "${TAURIDIR}\installer\familjen-grotesk.ttf"
    File "/oname=$PLUGINSDIR\header.png" "${TAURIDIR}\installer\header.png"
    !if "${UN}" == ""
      File "/oname=$PLUGINSDIR\sidebar.png" "${TAURIDIR}\installer\sidebar.png"
    !endif
    ; 0x10 keeps the fonts private to this process
    System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\gloock.ttf", i 0x10, p 0)'
    System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\grotesk.ttf", i 0x10, p 0)'
    CreateFont $DarziBodyFont "Familjen Grotesk" 10 400
    CreateFont $DarziTitleFont "Gloock" 16 400

    ; Title bar: border, background and text. Windows 10 ignores this.
    System::Call "dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 34, *i ${DARZI_ULTRAMARINE_BGR}, i 4)"
    System::Call "dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 35, *i ${DARZI_ULTRAMARINE_BGR}, i 4)"
    System::Call "dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 36, *i ${DARZI_PAPER_BGR}, i 4)"

    SetCtlColors $HWNDPARENT "" ${DARZI_MIST}
    ; Next, Cancel, Back
    !insertmacro DARZI_BUTTON 1
    !insertmacro DARZI_BUTTON 2
    !insertmacro DARZI_BUTTON 3

    GetDlgItem $DarziControl $HWNDPARENT 1034
    SetCtlColors $DarziControl "" ${DARZI_ULTRAMARINE}
    GetDlgItem $DarziControl $HWNDPARENT 1037
    SetCtlColors $DarziControl ${DARZI_PAPER} ${DARZI_ULTRAMARINE}
    SendMessage $DarziControl ${WM_SETFONT} $DarziTitleFont 1
    !insertmacro DARZI_PLACE $DarziControl 10 4 200 14
    GetDlgItem $DarziControl $HWNDPARENT 1038
    SetCtlColors $DarziControl ${DARZI_ON_BLUE} ${DARZI_ULTRAMARINE}
    SendMessage $DarziControl ${WM_SETFONT} $DarziBodyFont 1
    !insertmacro DARZI_PLACE $DarziControl 11 20 200 11
    GetDlgItem $DarziControl $HWNDPARENT 1046
    !insertmacro DARZI_PICTURE $DarziControl "$PLUGINSDIR\header.png"

    ; NSIS signs this line twice, once for its shadow.
    GetDlgItem $DarziControl $HWNDPARENT 1028
    SendMessage $DarziControl ${WM_SETTEXT} 0 "STR:"
    GetDlgItem $DarziControl $HWNDPARENT 1256
    EnableWindow $DarziControl 1
    SetCtlColors $DarziControl ${DARZI_MUTED} ${DARZI_MIST}
    SendMessage $DarziControl ${WM_SETFONT} $DarziBodyFont 1
    SendMessage $DarziControl ${WM_SETTEXT} 0 "STR:Version ${VERSION}"
  FunctionEnd

  ; Colors and fonts for the page that is about to be shown
  Function ${UN}DarziPaint
    ${If} $DarziPlain = 1
      Return
    ${EndIf}
    ; Separator lines
    !insertmacro DARZI_HIDE 1035
    !insertmacro DARZI_HIDE 1036
    !insertmacro DARZI_HIDE 1045

    ; The page before this one can still be there, so all pages are painted.
    StrCpy $DarziPage 0
    ${Do}
      FindWindow $DarziPage "#32770" "" $HWNDPARENT $DarziPage
      ${If} $DarziPage = 0
        ${ExitDo}
      ${EndIf}
      ; Welcome and Finish begin with a picture, then the title. nsDialogs counts its controls from 1200.
      GetDlgItem $DarziControl $DarziPage 1200
      System::Call "user32::GetWindowLongW(p $DarziControl, i ${GWL_STYLE}) i.s"
      Exch $0
      IntOp $0 $0 & 0x1F
      ${If} $0 = ${SS_BITMAP}
        !insertmacro DARZI_PICTURE $DarziControl "$PLUGINSDIR\sidebar.png"
        !insertmacro DARZI_PAGE ${DARZI_PAPER}
        GetDlgItem $DarziControl $DarziPage 1201
        SendMessage $DarziControl ${WM_SETFONT} $DarziTitleFont 1
      ${Else}
        !insertmacro DARZI_PAGE ${DARZI_MIST}
      ${EndIf}
      Pop $0
    ${Loop}
  FunctionEnd

  ; Windows keeps the font files open until they are given back.
  Function ${DOT}onGUIEnd
    System::Call 'gdi32::RemoveFontResourceExW(w "$PLUGINSDIR\gloock.ttf", i 0x10, p 0)'
    System::Call 'gdi32::RemoveFontResourceExW(w "$PLUGINSDIR\grotesk.ttf", i 0x10, p 0)'
  FunctionEnd
!macroend

!macro DARZI_HIDE ID
  GetDlgItem $DarziControl $HWNDPARENT ${ID}
  ShowWindow $DarziControl ${SW_HIDE}
!macroend

; Moves a control. The numbers are dialog units, so they follow the screen scale.
!macro DARZI_PLACE CONTROL X Y WIDTH HEIGHT
  System::Store S
  System::Call "*(i ${X}, i ${Y}, i ${WIDTH}, i ${HEIGHT})p.r1"
  System::Call "user32::MapDialogRect(p $HWNDPARENT, p r1)"
  System::Call "*$1(i.r2, i.r3, i.r4, i.r5)"
  System::Free $1
  System::Call "user32::MoveWindow(p ${CONTROL}, i r2, i r3, i r4, i r5, i 1)"
  System::Store L
!macroend

; NSIS reads colors when it compiles, so this cannot be a function that is told the color.
!macro DARZI_PAGE BACK
  SetCtlColors $DarziPage "" ${BACK}
  StrCpy $DarziControl 0
  ${Do}
    FindWindow $DarziControl "" "" $DarziPage $DarziControl
    ${If} $DarziControl = 0
      ${ExitDo}
    ${EndIf}
    SendMessage $DarziControl ${WM_SETFONT} $DarziBodyFont 1
    System::Call "user32::GetClassNameW(p $DarziControl, t.s, i 64)"
    Pop $0
    ${If} $0 == "Static"
      SetCtlColors $DarziControl ${DARZI_INK} ${BACK}
    ${ElseIf} $0 == "Button"
      System::Call "user32::GetWindowLongW(p $DarziControl, i ${GWL_STYLE}) i.r0"
      IntOp $0 $0 & 0xF
      ; Links are drawn by nsDialogs in their own color.
      ${If} $0 <> ${BS_OWNERDRAW}
        SetCtlColors $DarziControl ${DARZI_INK} ${BACK}
      ${EndIf}
    ${ElseIf} $0 == "msctls_progress32"
      ; The bar takes its own color only without a visual style.
      System::Call 'uxtheme::SetWindowTheme(p $DarziControl, w " ", w " ")'
      SendMessage $DarziControl ${PBM_SETBARCOLOR} 0 ${DARZI_ULTRAMARINE_BGR}
      SendMessage $DarziControl ${PBM_SETBKCOLOR} 0 ${DARZI_TRACK_BGR}
    ${EndIf}
  ${Loop}
!macroend

!macro DARZI_BUTTON ID
  GetDlgItem $DarziControl $HWNDPARENT ${ID}
  SetCtlColors $DarziControl "" ${DARZI_MIST}
  SendMessage $DarziControl ${WM_SETFONT} $DarziBodyFont 1
!macroend

; The version is known only after this file, so the functions wait for a later hook.
!macro NSIS_HOOK_PREFINISHPAGE
  !insertmacro DARZI_FUNCTIONS "" "."
  !insertmacro DARZI_FUNCTIONS "un." "un."
!macroend
