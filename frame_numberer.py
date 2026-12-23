#! /usr/bin/env python

import os
from datetime import date

from collections import defaultdict


def get_frames_per_day_count(files) -> dict[int, int]:
    smallest_date = None

    d: dict[int, int] = defaultdict(lambda: 0)

    for f in files:
        str_date, _, time = f.partition("_")
        date_date = date.fromisoformat(str_date)
        smallest_date = smallest_date or date_date
        diff_with_smallest = date_date - smallest_date
        d[diff_with_smallest.days] += 1

    return d


class MineDelta:
    def __init__(self, millis):
        self.total_millis = millis
        self._private_init()

    def _private_init(self):
        self.hours, rest = map(int, divmod(self.total_millis, 3600000))
        self.minutes, rest = divmod(rest, 60000)
        self.seconds, self.millis = divmod(rest, 1000)

    def __str__(self):
        return (
            f"{self.hours:02d}:{self.minutes:02d}:{self.seconds:02d},{self.millis:03d}"
        )

    def __add__(self, other):
        return MineDelta(self.total_millis + other.total_millis)


def main():
    files = os.listdir(".")
    files.sort()

    fps = 25

    d = get_frames_per_day_count(filter(lambda x: x.endswith(".jpg"), files))
    frame_length = 1000 / fps

    lengths = {k: MineDelta(frame_length * v) for k, v in d.items()}

    last_length = MineDelta(0)
    for i, (day, length) in enumerate(lengths.items()):
        length += last_length
        print(f"{i}\n{last_length} --> {length}\n{day}\n")
        last_length = length


if __name__ == "__main__":
    main()
