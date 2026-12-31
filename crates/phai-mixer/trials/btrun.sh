#!/bin/sh
# btrun.sh: in the machine, as root: phai-bt-sim's pretend speaker heard through whichever sound server runs. phai-bluetooth, phai-bt-sim, phai-sound
# and tone.sh (runs `phai-bt-sim tone HZ SECONDS` as the person, its output to a file: one that holds the scenario's own makes it wait) in /root/bt
cd /root/bt; setsid su somsri -s /bin/sh -c "XDG_RUNTIME_DIR=/run/user/1000 HOME=/home/somsri exec /root/bt/phai-sound bluetooth" >sound.log 2>&1 </dev/null &
sleep 1; renice -n -11 -p $(pidof phai-sound) >/dev/null
PHAI_TONE=/root/bt/tone.sh timeout 150 ./phai-bt-sim run speaker > run.log 2>&1; echo "ended with $?"
grep -E "heard|FAILED|Expect|sim: speaker|broken|lost" run.log | cut -c1-220; tail -3 sound.log; kill $(pidof phai-sound)
