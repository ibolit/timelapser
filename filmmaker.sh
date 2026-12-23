#!/bin/zsh

OUT_DIR="balanced"
mkdir -p "$OUT_DIR"

setopt nullglob
files=(*.jpg)

for img in "${files[@]}"; do
  # 2. Inspect image and calculate Green-to-Red and Green-to-Blue multipliers in one pass
  stats=($(magick "$img" -format "%[fx:mean.r] %[fx:mean.g] %[fx:mean.b] %[fx:mean.g/mean.r] %[fx:mean.g/mean.b]" info:))

  r_mean=${stats[1]}
  g_mean=${stats[2]}
  b_mean=${stats[3]}
  r_mult=${stats[4]}
  b_mult=${stats[5]}
  # 3. Apply multipliers and strip problematic orientation metadata into balanced/
magick "$img" \
    -strip \
    -channel R -evaluate multiply "$r_mult" \
    -channel B -evaluate multiply "$b_mult" \
    +channel "$OUT_DIR/$img"
done
