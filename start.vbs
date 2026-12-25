' Silent background launcher for SparkIn (星嵌) - Used by Windows Startup
Option Explicit
Dim fso, sh, root, appExe
Set fso = CreateObject("Scripting.FileSystemObject")
Set sh  = CreateObject("WScript.Shell")

root   = fso.GetParentFolderName(WScript.ScriptFullName)
appExe = root & "\SparkIn.exe"

sh.CurrentDirectory = root
If fso.FileExists(appExe) Then
  sh.Run """" & appExe & """ --silent", 0, False
End If
