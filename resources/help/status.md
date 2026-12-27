# Status bar

Widget and split modes display the status bar above your input. Type
`/status` in any mode for a text summary. Reader mode keeps the bar
out of the transcript.

The default uses a single row inspired by TinyFugue. At 80 columns
it looks like this when idle and when there is activity.

```text
 (no world)                                                                11:58
 More 12    Aardwolf                                        Active 2  Log  11:58
```

The teal badge shows the foreground world. The default world field uses
`compact = true` to mark a disconnected world with a leading `!`. The
active tab appears alongside it when multiple tabs are open. `More`
counts lines below the scrollback view. On the right, `Active` counts
other worlds with activity, `Log` indicates logging and the clock shows
local time. Inactive fields take up no space.

Scripts can populate `read`, `mail`, `insert` and `kbnum` with
`ui.status.set()`.

## Commands

- `/status fields` lists built-in fields. `/status layout` shows the effective layout.
- `/status add hp --row 2` adds a second row for a custom value.
- `/status move hp 1 --row 1` moves hp to the first position in the first row.
- `/status remove hp` removes the field from the layout.
- `/status hide` and `/status show` toggle visibility without losing the layout.
- `/status reset` restores the default layout.
- `/clock off`, `/clock on` and `/clock %I:%M %p` change the clock.

These commands edit the shared layout. Add `-w` to edit a copy for this
world only. Use `/status reset -w` to follow shared changes again.
Row and position numbers start at 1. Changes last for the session.
Put Lua configuration in startup or world scripts to reapply it on load.

## Lua layouts

```lua
ui.status.layout({
    rows = {
        {
            {field="hp", width=16},
            {text="│"},
            {field="mana", padding=1},
        },
        {
            {field="world", fg="cyan", bold=true},
            {field="tab"},
            {field="more"},
            {field="active"},
            {field="log"},
            {field="clock", align="right", format="%H:%M"},
        },
    },
})
```

Use one to five rows. The built-ins are `world`, `connection`, `host`,
`port`, `tags`, `tab`, `tabs`, `worlds`, `more`, `active`, `unread`, `log`
and `clock`. Use a different name for custom fields. Fields size to
their content unless given a width in terminal columns. Padding applies
on both sides. On narrow screens the foreground world takes priority.

`ui.status.get_layout()` returns a copy of the effective layout. Pass
`{scope="global"}` to get the shared layout. For a world override use
`ui.status.layout(layout, {scope="world"})`. The same scope options apply
to `ui.status.hide()`, `ui.status.show()` and `ui.status.reset()`.

## Values and accessibility

```lua
ui.status.set("mana", {spans={
    {text="MP ", fg="blue"}, {text="65", bold=true},
}})
ui.status.set("hp", {
    text="HP 80/400", fg="#ff8050", bold=true,
    severity="critical",
    accessibility={
        label="Health", role="meter", value=80,
        minimum=0, maximum=400, announce="polite",
        description="Hit points remaining",
    },
})
```

Update values from triggers, GMCP or timers. `ui.status.set("hp", "HP 320")`
and `ui.status.clear("hp")` affect the callback's world. Use a final
`{scope="global"}` argument to set or clear a shared fallback.
Use `ui.status.describe()` for a plain text summary.

Style a field, a value or individual spans. Use named, indexed (0–255) or
hex RGB colors for `fg` and `bg`. Flags include `bold`, `dim`, `italic`,
`underline`, `reverse` and `crossed_out`. Text also accepts ANSI SGR.
High contrast overrides colors.

Severity can be `normal`, `success`, `informational`, `warning` or `critical`.
Accessible roles are `text`, `status`, `meter`, `progress` and `alert`.
Meters and progress require a numeric value and maximum. Announcements
default to `off`. Choose `polite` or `assertive` for changes through the
widget AT-SPI bridge or reader mode with TTS. Warning and critical values
announce on severity changes. The clock stays silent.

## Migrating older scripts

Replace `blight.status_line(0, text)` with a named field in the layout
and `ui.status.set("message", text)` for a field named `message`.
Replace `blight.status_height(n)` with a layout containing n rows.
For zero height use `ui.status.hide()`.
