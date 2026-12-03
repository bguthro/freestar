#!/bin/sh
# On the scope, as root: sample the imx462 sync state every 0.25 s for $1 seconds.
#   master-gpios (79) and xvs-gpios (71) levels, whether the XHS PWM on
#   ff440010 is enabled, and the imx462_hrtimer's next expiry (ns) from
#   /proc/timer_list. Prints: "<epoch> master=<hi|lo> xvs=<hi|lo> pwm=<on|off> timer=<expiry|none>".
# Does NOT open the sensor subdev: opening /dev/v4l-subdev* resets sensor
# controls (docs/specs/drivers/imx462-zwo-delta.md), so it is not read-only.
end=$(( $(date +%s) + $1 ))
while [ "$(date +%s)" -lt "$end" ]; do
  m=$(grep "gpio-79 " /sys/kernel/debug/gpio | awk '{print $NF}')
  x=$(grep "gpio-71 " /sys/kernel/debug/gpio | awk '{print $NF}')
  p=$(sed -n '/ff440010/,+1p' /sys/kernel/debug/pwm | tail -1 | grep -q " enabled " && echo on || echo off)
  t=$(awk '/imx462_hrtimer/{getline; if ($1=="#" && $2=="expires") {split($4,a,"-"); print a[1]; exit}}' /proc/timer_list)
  echo "$(date +%s.%N | cut -c1-14) master=$m xvs=$x pwm=$p timer=${t:-none}"
  sleep 0.25
done
