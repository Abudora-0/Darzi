# Exports one Office file to PDF. The file is a private copy made by Darzi.
param([string]$App, [string]$Source, [string]$Target)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$exe = @{ word = 'WINWORD.EXE'; excel = 'EXCEL.EXE'; powerpoint = 'POWERPNT.EXE' }[$App]
$running = @(Get-CimInstance Win32_Process -Filter "Name='$exe'" | ForEach-Object ProcessId)
$office = $null
try {
    $office = New-Object -ComObject "$App.Application"
    # Only an instance started here for automation may ever be stopped by Darzi.
    Get-CimInstance Win32_Process -Filter "Name='$exe'" |
        Where-Object { $running -notcontains $_.ProcessId -and $_.CommandLine -match 'Embedding' } |
        ForEach-Object { Write-Output "PID $($_.ProcessId)" }
    $office.AutomationSecurity = 3
    # A wrong password makes locked files fail at once instead of showing a hidden prompt.
    $nopass = 'darzi-no-password'
    switch ($App) {
        'word' {
            $office.Visible = $false
            $office.DisplayAlerts = 0
            $file = $office.Documents.Open($Source, $false, $true, $false, $nopass)
            $file.ExportAsFixedFormat($Target, 17)
            $file.Close(0)
            if ($office.Documents.Count -eq 0) { $office.Quit(0) }
        }
        'excel' {
            $office.Visible = $false
            $office.DisplayAlerts = $false
            $file = $office.Workbooks.Open($Source, 0, $true, 5, $nopass)
            $file.ExportAsFixedFormat(0, $Target)
            $file.Close($false)
            if ($office.Workbooks.Count -eq 0) { $office.Quit() }
        }
        'powerpoint' {
            # PowerPoint has a single instance, so this may be the one already in use.
            $file = $office.Presentations.Open("$Source::$nopass", -1, 0, 0)
            $file.SaveAs($Target, 32)
            $file.Close()
            if ($running.Count -eq 0 -and $office.Presentations.Count -eq 0) { $office.Quit() }
        }
    }
    Write-Output 'DONE'
} catch {
    Write-Output "ERROR $($_.Exception.Message)"
    exit 1
} finally {
    if ($office) { [void][Runtime.InteropServices.Marshal]::ReleaseComObject($office) }
}
