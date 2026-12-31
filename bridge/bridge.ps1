# AI 額度監控：Claude Code 的 status line 橋接腳本（直接裝在 Windows 的 Claude Code）。
#
# 行為與 bridge.sh 相同：stdin 有 rate_limits 時寫到收件檔，再把同一份 JSON
# 交給使用者原本的 status line。任何寫檔問題都不輸出訊息，也不影響原本的 status line。
#
# 同一個資料夾裡的設定（UTF-8）：
#   inbox-path        收件檔的完整路徑
#   original-command  使用者原本的 status line 指令（沒有就不需要這個檔案）
#
# 這個檔案要保留 UTF-8 BOM，否則 Windows PowerShell 5.1 會用系統字碼頁讀取。

$ErrorActionPreference = 'Stop'

# 以位元組讀取，避免系統字碼頁破壞中文。
$buffer = New-Object IO.MemoryStream
[Console]::OpenStandardInput().CopyTo($buffer)
$bytes = $buffer.ToArray()

if ([Text.Encoding]::UTF8.GetString($bytes).Contains('"rate_limits"')) {
    $part = $null
    try {
        $inbox = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'inbox-path')).Trim()
        $part = "$inbox.tmp.$PID"
        [IO.File]::WriteAllBytes($part, $bytes)
        Move-Item -LiteralPath $part -Destination $inbox -Force
    } catch {
        try { if ($part) { [IO.File]::Delete($part) } } catch {}
    }
}

$saved = Join-Path $PSScriptRoot 'original-command'
if (-not [IO.File]::Exists($saved)) { exit 0 }
$original = [IO.File]::ReadAllText($saved)

$start = New-Object Diagnostics.ProcessStartInfo
$start.UseShellExecute = $false
$start.RedirectStandardInput = $true # stdout 與 stderr 直接沿用，輸出不經過轉碼

# Claude Code 有 Git Bash 就用它執行 status line，沒有才用 PowerShell，這裡跟著它。
$bash = $null
if ($env:MSYSTEM) {
    # 用 PATH 找，否則會先找到 System32 裡屬於 WSL 的 bash.exe。
    $bash = Get-Command bash.exe -CommandType Application -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -notlike "$env:SystemRoot\*" } | Select-Object -First 1
}
if ($bash) {
    $start.FileName = $bash.Path
    $start.Arguments = '-c "eval \"$AIQM_ORIGINAL\""'
    $start.EnvironmentVariables['AIQM_ORIGINAL'] = $original
} else {
    # 命令列的引號規則：引號前的反斜線要加倍，引號本身要加反斜線。
    $quoted = [regex]::Replace($original, '(\\*)("|$)', {
        param($m)
        $slashes = $m.Groups[1].Value * 2
        if ($m.Groups[2].Value) { $slashes + '\"' } else { $slashes }
    })
    $start.FileName = 'powershell.exe'
    $start.Arguments = '-NoProfile -Command "' + $quoted + '"'
}

# 主控台是 UTF-8 時，.NET 會先寫入 BOM，原本的 status line 就會讀到多餘的字元。
try {
    if ([Console]::InputEncoding.GetPreamble().Length) {
        [Console]::InputEncoding = New-Object Text.UTF8Encoding($false)
    }
} catch {}

$process = [Diagnostics.Process]::Start($start)
try {
    $process.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
    $process.StandardInput.BaseStream.Close()
} catch {} # 原本的 status line 可以不讀 stdin
$process.WaitForExit()
exit $process.ExitCode
