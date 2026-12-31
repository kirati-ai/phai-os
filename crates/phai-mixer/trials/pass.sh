# How long three threads take to wake each other round (examples/late.rs, `pass`), alone and beside 8 programs that only run, run as late.sh is.
S=${S:-6}
late="/bin/late"
echo "alone"; $late pass $S
i=0; while [ $i -lt 8 ]; do $late burn $((S * 7)) & i=$((i + 1)); done
sleep 1
echo "beside 8"; $late pass $S
echo "beside 8, 1 ms of work"; $late pass $S 1000
echo "beside 8, 3 ms of work"; $late pass $S 3000
echo "beside 8, three at once, 1 ms of work"; $late pass $S 1000 & $late pass $S 1000 & $late pass $S 1000 &
sleep $S; wait
