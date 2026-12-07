$ErrorActionPreference = 'Stop'
$paths = [Environment]::GetFolderPath('ProgramFiles'), [Environment]::GetFolderPath('ProgramFilesX86')
$bin = $paths | Where-Object { $_ } |
    ForEach-Object { Join-Path $_ 'RustDesk\RustDesk.exe' } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
    Select-Object -First 1
if (!$bin) { exit 2 }
if ((Get-Service -Name 'RustDesk' -ErrorAction SilentlyContinue).Status -ne 'Running') { exit 3 }

function Invoke-RustDesk($arguments) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $bin
    $start.WorkingDirectory = Split-Path -Parent $bin
    $start.Arguments = $arguments
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $process = [Diagnostics.Process]::Start($start)
    try {
        $output = $process.StandardOutput.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw 'RustDesk CLI failed' }
        $output.Trim()
    } finally {
        $process.Dispose()
    }
}

$null = Invoke-RustDesk "--option direct-server $value"
if ((Invoke-RustDesk '--option direct-server') -cne $value) { exit 4 }
exit 0
