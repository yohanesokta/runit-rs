#!/usr/bin/sh
setsid ./target/release/runitrsd > ./log/runit-rs.log 2>&1 < /dev/null &

# /dev/shm/runitrs.sock <- group(runitrs)
# /bin/runitrsd <- id(root)
# /bin/runitrs <- id(root)