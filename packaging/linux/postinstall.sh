#!/bin/sh
# Allows capturing without root. Some filesystems can't store that, and opening capture files works without
setcap cap_net_raw=ep /usr/bin/reliquary-archiver ||
    echo "reliquary-archiver: could not allow capturing, only capture files will work" >&2
