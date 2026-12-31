# How late a sleeper is woken (examples/late.rs), alone and beside programs that only run. In a machine of four processors:
#   PHAI=KERNEL.exe sh crates/phai-tools/tests/side/linux.sh run crates/phai-mixer/trials/late.sh bin/late=PATH/late@0755
# Without PHAI= the same on Linux.
for r in 1 2 3 4 5; do echo "alone $r"; nice -n -11 /bin/late watch 4; done
i=0; while [ $i -lt 8 ]; do /bin/late burn 26 & i=$((i+1)); done; sleep 1
for r in 1 2 3; do echo "beside 8, -11, $r"; nice -n -11 /bin/late watch 4;  echo "beside 8, 0, $r"; /bin/late watch 4; done
wait
