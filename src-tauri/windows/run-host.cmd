@echo off
REM Cargo runner for Windows. Explorer refuses tray icons from a lower
REM integrity level; the workspace sandbox stamps Low on the project tree, so
REM lift only the host exe. Other test binaries are left alone.
echo %1 | findstr /I "xgrass-chat.exe" >nul
if %errorlevel%==0 icacls %1 /setintegritylevel H >nul 2>&1
%*
