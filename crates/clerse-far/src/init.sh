exec 3<&0 </dev/null >&2
read -r _ <&3 &
we_are_wanted=$!
exec 3<&-

sshd=$(command -v sshd) || {
  echo "sshd is missing: install the ssh server (openssh-server on Debian and Ubuntu, openssh elsewhere)"
  exit 1
}
if [ -d /opt/clerse ]; then
  CLERSE_CLAUDE_BIN=/opt/clerse/clerse-fake-claude CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none \
    FAKE_CLAUDE_FIXTURE=/opt/clerse/fixture.ndjson /opt/clerse/clerse-daemon >/tmp/daemon.log 2>&1 &
  until grep -q "listening on" /tmp/daemon.log; do
    kill -0 $! || { cat /tmp/daemon.log; exit 1; }
    sleep 0.01
  done
fi
{ "$sshd" -D -e -f /far/sshd_config -p "$1"; kill $we_are_wanted; } &
wait $we_are_wanted
