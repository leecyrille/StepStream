"""How late the game stamped the made-up pad's presses: lateness.py <name> <pad's times> <game's>"""
import bisect, sys

name, pad, game = sys.argv[1], *(
    [int(line.split()[0]) for line in open(p) if line[:1].isdigit()] for p in sys.argv[2:4]
)
late = []
for t in game:
    i = bisect.bisect_right(pad, t + 2_000_000) - 1
    if i >= 0 and t - pad[i] < 60_000_000:
        late.append((t - pad[i]) / 1e6)
late.sort()
if late:
    n = len(late)
    print(
        f"{name}: {n} presses, mean {sum(late) / n:.2f} ms late, median {late[n // 2]:.2f}, "
        f"95% under {late[n * 95 // 100]:.2f}, most {late[-1]:.2f}"
    )
else:
    print(f"{name}: the game saw none of {len(pad)} presses")
