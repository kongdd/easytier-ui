@echo off
setlocal
set "work=%TEMP%\easytier-installer-%RANDOM%-%RANDOM%"
mkdir "%work%\app" || exit /b 1
>"%work%\app\easytier-ui.exe" echo compiler fixture
>"%work%\rustdesk.msi" echo compiler fixture
"%~1" /Qp "/DPayload=%work%\app" "/DRustDeskMsi=%work%\rustdesk.msi" "/O%work%" "%~dp0..\scripts\package-easytier-ui-windows.iss"
set "result=%ERRORLEVEL%"
if not exist "%work%\EasyTier-UI-Setup-x64.exe" set "result=1"
rmdir /s /q "%work%"
exit /b %result%
