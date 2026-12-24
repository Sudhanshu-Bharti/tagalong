# Installs tagalong for the current user, or updates it. Pets and XP are kept. To run it:
#   powershell -c "irm https://raw.githubusercontent.com/Sudhanshu-Bharti/tagalong/main/install.ps1 | iex"

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # The progress bar makes downloads much slower.
    # Older versions of Windows do not offer this by themselves, and GitHub needs it.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072

    $folder = "$env:LOCALAPPDATA\Programs\tagalong"
    $exe = "$folder\tagalong.exe"
    New-Item -ItemType Directory -Force $folder | Out-Null

    Write-Host 'Downloading tagalong...'
    # Under another name first, so that a failed download leaves the old version working.
    Invoke-WebRequest 'https://github.com/Sudhanshu-Bharti/tagalong/releases/latest/download/tagalong.exe' -OutFile "$exe.new" -UseBasicParsing

    # Ask a running copy to quit, which saves its XP.
    $running = Get-Process tagalong -ErrorAction SilentlyContinue
    if ($running) {
        $running | ForEach-Object { taskkill /PID $_.Id | Out-Null }
        $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        if (Get-Process tagalong -ErrorAction SilentlyContinue) {
            throw 'tagalong is still running. Quit it from its tray icon, then try again.'
        }
    }
    Move-Item "$exe.new" $exe -Force

    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut("$env:APPDATA\Microsoft\Windows\Start Menu\Programs\tagalong.lnk")
    $shortcut.TargetPath = $exe
    $shortcut.Save()

    # If it starts with Windows, it may still be from another folder.
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    if ((Get-ItemProperty $run -ErrorAction SilentlyContinue).tagalong) {
        Set-ItemProperty $run tagalong "`"$exe`""
    }

    Start-Process $exe
    Write-Host 'Done! Your pet is on the taskbar. Next time, start tagalong from the Start menu.'
}
