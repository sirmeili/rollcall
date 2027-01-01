#!/bin/bash
# Print kernel segfaults and stalls since this boot.
journalctl -k -b 0 2>/dev/null | grep -iE "segfault|rcu_preempt detected stalls|blocked for more than|oom-kill" | tail -20
