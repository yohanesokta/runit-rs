#!/usr/bin/sh
setsid ./target/release/runitrsd > ./log/runit-rs.log 2>&1 < /dev/null &