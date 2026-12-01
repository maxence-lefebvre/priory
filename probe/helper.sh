{ date; env | grep PRIORY_PROBE; } > /tmp/probe-helper.txt 2>&1
echo '{"X-Probe-Helper":"ran"}'
