def await_candidate(reconcile: str, timeout: int) -> None:
    """Wait for the attempt's candidate. An attempt that ended otherwise, or
    not in time, fails at once or then, after printing the reconcile answer and
    the whole journal of the box's CI units."""
    try:
        box.wait_until_succeeds(reconcile + " | jq -e '.state | IN(\"candidate\", \"unknown\", \"cancelled\")'", timeout=timeout)
        box.succeed(reconcile + " | jq -e '.state == \"candidate\"'")
    except Exception:
        # the unit writes why just after its journal says unknown: wait for it to end
        box.execute("timeout 60 sh -c 'while systemctl list-units --no-legend \"commonty-ci-*\" | grep -qE \"commonty-ci-[0-9a-f]{16}\"; do sleep 1; done'")
        print(box.execute(reconcile + " 2>&1; echo; journalctl --no-pager -u 'commonty-ci-*' 2>&1")[1])
        raise


