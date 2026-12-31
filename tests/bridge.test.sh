#!/bin/sh
# bridge/bridge.sh 的測試。執行方式：sh tests/bridge.test.sh
# 每個案例都在自己的暫存資料夾裡，放一份真正的 bridge.sh 來執行。

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
sample='{"session_id":"s1","rate_limits":{"five_hour":{"used_percentage":38,"resets_at":1798705800}}}'

# setup <案例名稱> [收件檔的資料夾]：準備 $bridge（腳本資料夾）與 $inbox（收件檔路徑）
setup() {
  name=$1
  ok=1
  bridge=$tmp/$name/bridge
  inbox_dir=${2:-$tmp/$name/inbox}
  inbox=$inbox_dir/claude.json
  mkdir -p "$bridge" "$inbox_dir"
  cp "$root/bridge/bridge.sh" "$bridge/bridge.sh"
  printf '%s\n' "$inbox" > "$bridge/inbox-path"
}

# run <stdin 內容>：執行腳本，結果放在 $out、$err、$code
run() {
  printf '%s' "$1" | sh "$bridge/bridge.sh" > "$tmp/out" 2> "$tmp/err"
  code=$?
  out=$(cat "$tmp/out"; printf x); out=${out%x}
  err=$(cat "$tmp/err"; printf x); err=${err%x}
}

expect() { # <說明> <預期> <實際>
  if [ "$2" != "$3" ]; then
    ok=0
    printf '  %s：預期 [%s]，實際 [%s]\n' "$1" "$2" "$3"
  fi
}

finish() {
  if [ "$ok" = 1 ]; then echo "PASS $name"; else echo "FAIL $name"; failed=1; fi
}

inbox_content() { cat "$inbox" 2>/dev/null; }

setup writes_when_rate_limits_present
run "$sample"
expect 收件檔 "$sample" "$(inbox_content)"
expect 資料夾內的檔案 claude.json "$(ls "$inbox_dir")"
finish

setup keeps_old_file_when_rate_limits_missing
printf OLD > "$inbox"
run '{"model":{}}'
expect 收件檔 OLD "$(inbox_content)"
expect 結束代碼 0 "$code"
finish

setup path_with_space_and_chinese "$tmp/王 小明/inbox"
run "$sample"
expect 收件檔 "$sample" "$(inbox_content)"
finish

setup passes_output_and_exit_code
printf '%s' "cat >/dev/null; printf 'hi'; exit 3" > "$bridge/original-command"
run "$sample"
expect stdout hi "$out"
expect 結束代碼 3 "$code"
expect 收件檔 "$sample" "$(inbox_content)"
finish

setup original_receives_same_json
printf '%s' 'cat' > "$bridge/original-command"
run '{"model":{},"p":"C:\\new 100%"}'
expect stdout '{"model":{},"p":"C:\\new 100%"}' "$out"
finish

setup original_ignores_stdin
printf '%s' 'printf ok' > "$bridge/original-command"
run "$sample"
expect stdout ok "$out"
expect stderr '' "$err"
expect 收件檔 "$sample" "$(inbox_content)"
finish

setup unwritable_inbox_is_silent
printf 'a file' > "$tmp/$name/not-a-dir"
printf '%s\n' "$tmp/$name/not-a-dir/claude.json" > "$bridge/inbox-path"
printf '%s' 'printf ok' > "$bridge/original-command"
run "$sample"
expect stdout ok "$out"
expect stderr '' "$err"
expect 結束代碼 0 "$code"
finish

setup no_original_prints_nothing
run "$sample"
expect stdout '' "$out"
expect stderr '' "$err"
expect 結束代碼 0 "$code"
finish

[ "$failed" = 0 ] && echo "全部通過" || echo "有測試失敗"
exit "$failed"
