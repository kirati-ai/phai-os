#!/bin/sh
exec su somsri -s /bin/sh -c "XDG_RUNTIME_DIR=/run/user/1000 HOME=/home/somsri /root/bt/phai-bt-sim tone $1 $2" >>/tmp/tone.log 2>&1
