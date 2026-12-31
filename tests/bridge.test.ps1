# bridge/bridge.ps1 的測試。
# 執行方式：powershell -NoProfile -ExecutionPolicy Bypass -File tests\bridge.test.ps1
# 每個案例都在自己的暫存資料夾裡，放一份真正的 bridge.ps1 來執行。

$ErrorActionPreference = 'Stop'
$source = Join-Path (Split-Path $PSScriptRoot) 'bridge\bridge.ps1'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('aiqm-' + [Guid]::NewGuid().ToString('N'))
$utf8 = New-Object Text.UTF8Encoding($false)
$sample = '{"session_id":"s1","rate_limits":{"five_hour":{"used_percentage":38,"resets_at":1798705800}}}'
$copyBytes = '$i=[Console]::OpenStandardInput(); $o=[Console]::OpenStandardOutput(); $i.CopyTo($o)'
$script:failed = 0

# 主控台是 UTF-8 時，.NET 會在送給子程序的 stdin 前面加上 BOM。
if ([Console]::InputEncoding.GetPreamble().Length) { [Console]::InputEncoding = $utf8 }

function Setup($name, $inboxDir = (Join-Path $tmp "$name\inbox")) {
    $script:name = $name
    $script:ok = $true
    $script:bridge = Join-Path $tmp "$name\bridge"
    $script:inbox = Join-Path $inboxDir 'claude.json'
    [void][IO.Directory]::CreateDirectory($bridge)
    [void][IO.Directory]::CreateDirectory($inboxDir)
    if (Test-Path -LiteralPath $source) { [IO.File]::Copy($source, (Join-Path $bridge 'bridge.ps1')) }
    [IO.File]::WriteAllText((Join-Path $bridge 'inbox-path'), "$inbox`n", $utf8)
}

function Set-Original($command) {
    [IO.File]::WriteAllText((Join-Path $bridge 'original-command'), $command, $utf8)
}

# 執行腳本。$msystem 有值時，模擬 Claude Code 透過 Git Bash 執行。
function Run($json, $msystem = '', $path = $env:PATH) {
    $psi = New-Object Diagnostics.ProcessStartInfo
    $psi.FileName = 'powershell.exe'
    $psi.Arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $bridge 'bridge.ps1') + '"'
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $psi.RedirectStandardOutput = $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = $psi.StandardErrorEncoding = $utf8
    $psi.EnvironmentVariables['MSYSTEM'] = $msystem
    $psi.EnvironmentVariables['PATH'] = $path
    $p = [Diagnostics.Process]::Start($psi)
    $errors = $p.StandardError.ReadToEndAsync()
    $bytes = $utf8.GetBytes($json)
    try { $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length); $p.StandardInput.BaseStream.Close() } catch {}
    $script:out = $p.StandardOutput.ReadToEnd()
    $script:err = $errors.Result
    $p.WaitForExit()
    $script:code = $p.ExitCode
}

function Expect($what, $want, $got) {
    if ("$want" -cne "$got") {
        $script:ok = $false
        Write-Output "  ${what}：預期 [$want]，實際 [$got]"
    }
}

function Finish {
    if ($ok) { Write-Output "PASS $name" } else { Write-Output "FAIL $name"; $script:failed = 1 }
}

function Inbox { if (Test-Path -LiteralPath $inbox) { [IO.File]::ReadAllText($inbox, $utf8) } }

try {
    Setup 'writes_when_rate_limits_present'
    Run $sample
    Expect '收件檔' $sample (Inbox)
    Expect '資料夾內的檔案' 'claude.json' ((Get-ChildItem -LiteralPath (Split-Path $inbox)).Name -join ',')
    Finish

    Setup 'overwrites_unread_file'
    [IO.File]::WriteAllText($inbox, 'OLD')
    Run $sample
    Expect '收件檔' $sample (Inbox)
    Finish

    Setup 'keeps_old_file_when_rate_limits_missing'
    [IO.File]::WriteAllText($inbox, 'OLD')
    Run '{"model":{}}'
    Expect '收件檔' 'OLD' (Inbox)
    Expect '結束代碼' 0 $code
    Finish

    Setup 'path_with_space_and_chinese' (Join-Path $tmp '王 小明\inbox')
    Run $sample
    Expect '收件檔' $sample (Inbox)
    Finish

    Setup 'utf8_is_preserved'
    $chinese = $sample.Replace('"s1"', '"s1","cwd":"C:\\專案"')
    Run $chinese
    $want = [BitConverter]::ToString($utf8.GetBytes($chinese))
    $got = if (Test-Path -LiteralPath $inbox) { [BitConverter]::ToString([IO.File]::ReadAllBytes($inbox)) }
    Expect '位元組' $want $got
    Finish

    Setup 'passes_output_and_exit_code'
    Set-Original "[void][Console]::In.ReadToEnd(); [Console]::Out.Write('hi'); exit 3"
    Run $sample
    Expect 'stdout' 'hi' $out
    Expect '結束代碼' 3 $code
    Expect '收件檔' $sample (Inbox)
    Finish

    Setup 'original_receives_same_json'
    Set-Original $copyBytes
    Run '{"model":{},"p":"C:\\專案 100%"}'
    Expect 'stdout' '{"model":{},"p":"C:\\專案 100%"}' $out
    Finish

    Setup 'original_with_quotes'
    Set-Original '[Console]::Out.Write("a ""b"" \ c\")'
    Run $sample
    Expect 'stdout' 'a "b" \ c\' $out
    Finish

    Setup 'original_ignores_stdin'
    Set-Original "[Console]::Out.Write('ok')"
    Run $sample
    Expect 'stdout' 'ok' $out
    Expect 'stderr' '' $err
    Expect '收件檔' $sample (Inbox)
    Finish

    Setup 'unwritable_inbox_is_silent'
    $file = Join-Path $tmp "$name\not-a-dir"
    [IO.File]::WriteAllText($file, 'a file')
    [IO.File]::WriteAllText((Join-Path $bridge 'inbox-path'), "$file\claude.json", $utf8)
    Set-Original "[Console]::Out.Write('ok')"
    Run $sample
    Expect 'stdout' 'ok' $out
    Expect 'stderr' '' $err
    Expect '結束代碼' 0 $code
    Finish

    Setup 'no_original_prints_nothing'
    Run $sample
    Expect 'stdout' '' $out
    Expect 'stderr' '' $err
    Expect '結束代碼' 0 $code
    Finish

    Setup 'git_bash_runs_original'
    $gitBin = Join-Path $env:ProgramFiles 'Git\usr\bin'
    if (Test-Path -LiteralPath (Join-Path $gitBin 'bash.exe')) {
        Set-Original 'in=$(cat); printf "%s|%s" "$in" "a \"b\" $((1+1))"; exit 4'
        Run '{"p":"C:\\專案"}' 'MINGW64' "$gitBin;$env:PATH"
        Expect 'stdout' '{"p":"C:\\專案"}|a "b" 2' $out
        Expect '結束代碼' 4 $code
        Finish
    } else {
        Write-Output "SKIP $name（沒有安裝 Git Bash）"
    }
} finally {
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force }
}
if ($failed) { Write-Output '有測試失敗' } else { Write-Output '全部通過' }
exit $failed
