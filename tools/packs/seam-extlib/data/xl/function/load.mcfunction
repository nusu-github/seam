# The registers of this pack. A Seam pack that binds them with `in "..."`
# creates them too, as `dummy`; when it loads first, the `add` here fails.
scoreboard objectives add xl.io dummy "xl registers"
scoreboard objectives add xl.calls dummy
# An objective with a criterion: it stays `dummy` unless this pack loads first
scoreboard objectives add xl.trig trigger
