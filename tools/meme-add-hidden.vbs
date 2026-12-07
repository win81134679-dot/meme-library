' Right-click shim: runs "meme.exe add" with no console window flash (meme.exe is a console program).
' Usage: wscript.exe meme-add-hidden.vbs <meme.exe> [<library folder>] <image file>
' Without a library folder, meme add uses the library recorded in settings.json (the installer does this).
' Keep this file ASCII only: wscript reads non-UTF-16 scripts as the ANSI code page.
If WScript.Arguments.Count < 2 Then WScript.Quit 2
Set shell = CreateObject("WScript.Shell")
If WScript.Arguments.Count = 2 Then
  cmd = """" & WScript.Arguments(0) & """ add """ & WScript.Arguments(1) & """"
Else
  cmd = """" & WScript.Arguments(0) & """ add --library """ & WScript.Arguments(1) & """ """ & WScript.Arguments(2) & """"
End If
WScript.Quit shell.Run(cmd, 0, True)
