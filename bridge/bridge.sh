#!/bin/sh
# AI 額度監控：Claude Code 的 status line 橋接腳本（WSL 與 Mac）。
#
# stdin 是 Claude Code 提供的 JSON。內容有 rate_limits 時寫到收件檔，
# 再把同一份 JSON 交給使用者原本的 status line。
# 任何寫檔問題都不輸出訊息，也不影響原本的 status line。
#
# 同一個資料夾裡的設定：
#   inbox-path        收件檔的完整路徑
#   original-command  使用者原本的 status line 指令（沒有就不需要這個檔案）

here=$(dirname "$0")
# 結尾加 x 再去掉，讓 $(...) 不會吃掉輸入最後的換行。
input=$(cat; printf x)
input=${input%x}

save() (
  umask 077
  inbox=$(cat "$here/inbox-path") || exit
  part=$inbox.tmp.$$
  if printf '%s' "$input" > "$part" && mv -f "$part" "$inbox"; then :; else rm -f "$part"; fi
)

case $input in
  *'"rate_limits"'*) save >/dev/null 2>&1 ;;
esac

[ -f "$here/original-command" ] || exit 0
original=$(cat "$here/original-command")
printf '%s' "$input" 2>/dev/null | sh -c "$original"
