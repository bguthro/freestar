#!/bin/sh
# On the scope, as root: fraction of samples in which Linux GPIO $1 reads "hi",
# over $2 batches of 100 samples. Used for the heater (GPIO 82) software PWM.
# Prints one line per batch: "batch N hi=K/100", then the final line state.
n_batches=${2:-8}
for b in $(seq "$n_batches"); do
  n=0
  for i in $(seq 100); do
    grep "gpio-$1 " /sys/kernel/debug/gpio | grep -q " hi" && n=$((n+1))
  done
  echo "batch $b hi=$n/100"
done
grep "gpio-$1 " /sys/kernel/debug/gpio
