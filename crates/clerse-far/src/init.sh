exec 3<&0 </dev/null >&2
read -r _ <&3 &
we_are_wanted=$!
exec 3<&-

serve() {
  sshd=$(command -v sshd) || {
    echo "sshd is missing: install the ssh server (openssh-server on Debian and Ubuntu, openssh elsewhere)"
    return 1
  }
  if [ -d /opt/clerse ]; then
    mkfifo /tmp/daemon.said
    {
      CLERSE_CLAUDE_BIN=/opt/clerse/clerse-fake-claude CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none \
        FAKE_CLAUDE_FIXTURE=/opt/clerse/fixture.ndjson /opt/clerse/clerse-daemon 2>&1
      echo "the daemon ended"
    } | tee /tmp/daemon.said >/tmp/daemon.log &
    exec 4</tmp/daemon.said
    first=$(grep -m 1 -e "listening on" -e "the daemon ended" <&4)
    [ "$first" != "the daemon ended" ] || { cat /tmp/daemon.log; return 1; }
    cat <&4 >/dev/null &
    exec 4<&-
  fi
  "$sshd" -D -e -f /far/sshd_config -p "$1"
}
{ serve "$1"; kill $we_are_wanted; } &
wait $we_are_wanted
