require("lib")

-- Monitors
local mon_left  = "desc:Technical Concepts Ltd 27R83U X2414000812"
local mon_right = "desc:Technical Concepts Ltd 27R83U X2414000123"

hl.monitor({
    output              = mon_left,
    mode                = "highres @ highrr",
    position            = "0x0",
    scale               = "auto",
    bitdepth            = 10,
    supports_wide_color = true,
    supports_hdr        = true,
})

hl.monitor({
    output              = mon_right,
    mode                = "highres @ highrr",
    position            = "auto",
    scale               = "auto",
    bitdepth            = 10,
    supports_wide_color = true,
    supports_hdr        = true,
})

hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })

hl.config({
    general = {
        gaps_in          = 4,
        gaps_out         = 5,
        border_size      = 2,
        col              = {
            -- Quiet, matching the shell's glass: a soft white line, inactive barely there.
            active_border   = "rgba(ffffff59)",
            inactive_border = "rgba(ffffff14)",
        },
        resize_on_border = false,
        allow_tearing    = false,
        layout           = "dwindle",
    },
    decoration = {
        rounding         = 7,
        rounding_power   = 2,
        active_opacity   = 1.0,
        inactive_opacity = 1.0,

        shadow           = {
            enabled      = false,
            range        = 4,
            render_power = 3,
            color        = "rgba(1a1a1aee)",
        },

        blur             = {
            enabled = true,
            xray    = false, -- blur what's actually underneath, not just the wallpaper
            size    = 8,
            passes  = 3,
            popups  = true, -- translucent app menus (the Kvantum Glass theme) get frosted too
        },
    },
    animations = {
        enabled = true,
    },
    dwindle = {
        preserve_split = true,
    },
    master = {
        new_status = "master",
    },
    misc = {
        disable_hyprland_logo = true,
        -- A lock screen that restarts (the shell's, after a crash) takes the lock back over.
        allow_session_lock_restore = true,
        key_press_enables_dpms  = true,
        mouse_move_enables_dpms = true,
    },
    input = {
        kb_layout    = "se",
        kb_options   = "caps:escape_shifted_capslock",
        follow_mouse = 1,
        touchpad     = {
            natural_scroll       = true,
            disable_while_typing = true,
        },
    },
    xwayland = {
        force_zero_scaling     = true,
        create_abstract_socket = true,
    },
})

-- Animations
hl.curve("easeOutQuint", { type = "bezier", points = { { 0.23, 1 }, { 0.32, 1 } } })
hl.curve("easeInOutCubic", { type = "bezier", points = { { 0.65, 0.05 }, { 0.36, 1 } } })
hl.curve("linear", { type = "bezier", points = { { 0, 0 }, { 1, 1 } } })
hl.curve("almostLinear", { type = "bezier", points = { { 0.5, 0.5 }, { 0.75, 1 } } })
hl.curve("quick", { type = "bezier", points = { { 0.15, 0 }, { 0.1, 1 } } })

hl.animation({ leaf = "global", enabled = true, speed = 10, bezier = "default" })
hl.animation({ leaf = "border", enabled = true, speed = 5.39, bezier = "easeOutQuint" })
hl.animation({ leaf = "windows", enabled = true, speed = 4.79, bezier = "easeOutQuint" })
hl.animation({ leaf = "windowsIn", enabled = true, speed = 4.1, bezier = "easeOutQuint", style = "popin 87%" })
hl.animation({ leaf = "windowsOut", enabled = true, speed = 1.49, bezier = "linear", style = "popin 87%" })
hl.animation({ leaf = "fadeIn", enabled = true, speed = 1.73, bezier = "almostLinear" })
hl.animation({ leaf = "fadeOut", enabled = true, speed = 1.46, bezier = "almostLinear" })
hl.animation({ leaf = "fade", enabled = true, speed = 3.03, bezier = "quick" })
hl.animation({ leaf = "layers", enabled = true, speed = 3.81, bezier = "easeOutQuint" })
hl.animation({ leaf = "layersIn", enabled = true, speed = 4, bezier = "easeOutQuint", style = "fade" })
hl.animation({ leaf = "layersOut", enabled = true, speed = 1.5, bezier = "linear", style = "fade" })
hl.animation({ leaf = "fadeLayersIn", enabled = true, speed = 1.79, bezier = "almostLinear" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.39, bezier = "almostLinear" })
hl.animation({ leaf = "workspaces", enabled = true, speed = 1.94, bezier = "almostLinear", style = "fade" })
hl.animation({ leaf = "workspacesIn", enabled = true, speed = 1.21, bezier = "almostLinear", style = "fade" })
hl.animation({ leaf = "workspacesOut", enabled = true, speed = 1.94, bezier = "almostLinear", style = "fade" })
hl.animation({ leaf = "zoomFactor", enabled = true, speed = 7, bezier = "quick" })

-- Workspace monitor assignments
hl.workspace_rule({ workspace = "1", monitor = mon_right, default = true })
hl.workspace_rule({ workspace = "2", monitor = mon_right })
hl.workspace_rule({ workspace = "3", monitor = mon_right })
hl.workspace_rule({ workspace = "4", monitor = mon_right })
hl.workspace_rule({ workspace = "5", monitor = mon_right })
hl.workspace_rule({ workspace = "6", monitor = mon_left, default = true })
hl.workspace_rule({ workspace = "7", monitor = mon_left })
hl.workspace_rule({ workspace = "8", monitor = mon_left })
hl.workspace_rule({ workspace = "9", monitor = mon_left })
hl.workspace_rule({ workspace = "10", monitor = mon_left })

-- Apps opened when their workspace is created empty
local workspace_apps = {
    [1]  = LaunchOnce "zen-beta",
    [9]  = LaunchOnce "spotify",
    [10] = LaunchOnce "vesktop",
}

hl.on("workspace.created", function(ws)
    local cmd = workspace_apps[ws.id]
    if cmd == nil or not ws.is_empty then
        return
    end

    -- "silent" also withholds focus, so only use it for a workspace that isn't the active
    -- one (e.g. workspace 1 at startup when the other monitor has focus).
    local active = hl.get_active_workspace()
    if active ~= nil and active.id == ws.id then
        hl.exec_cmd(cmd)
    else
        hl.exec_cmd(cmd, { workspace = ws.addressable_name .. " silent" })
    end
end)

-- Smart gaps
hl.workspace_rule({ workspace = "w[tv1]", gaps_out = 0, gaps_in = 0 })
hl.workspace_rule({ workspace = "f[1]", gaps_out = 0, gaps_in = 0 })

-- Window rules
-- Claude's browser (the shell's `services::browser`): out of sight on its special workspace,
-- where the shell launches it too. A hidden window gets no frame callbacks, so a tab brought
-- to the front there never draws (and screenshots of it hang); `render_unfocused` keeps them
-- coming. It only takes when the window opens, not set on one that's open.
hl.window_rule({
    name             = "claude-browser",
    match            = { class = "^claude-browser$" },
    workspace        = "special:claude-browser silent",
    render_unfocused = true,
})

hl.window_rule({
    name        = "no-gaps-wtv1",
    match       = { float = false, workspace = "w[tv1]" },
    border_size = 0,
    rounding    = 0,
})

hl.window_rule({
    name        = "no-gaps-f1",
    match       = { float = false, workspace = "f[1]" },
    border_size = 0,
    rounding    = 0,
})

hl.window_rule({
    name           = "suppress-maximize-events",
    match          = { class = ".*" },
    suppress_event = "maximize",
})

hl.window_rule({
    name     = "fix-xwayland-drags",
    match    = {
        class      = "^$",
        title      = "^$",
        xwayland   = true,
        float      = true,
        fullscreen = false,
        pin        = false,
    },
    no_focus = true,
})

-- Layer rules
-- The shell animates its own surfaces (packages/shell/src/leave.rs): Hyprland's fades would
-- run over its own when one panel replaces another, and fade translucent glass out long before
-- opaque icons. Not the session menu: its whole-screen blur is the compositor's, and only the
-- compositor can fade it.
hl.layer_rule({
    name    = "shell-no-anim",
    match   = { namespace = "^(shell|shell:(calendar|sound|network|bluetooth|power|tailscale|picker|host|agents|tray|history|launcher|shelf|osd|notifications)|shell-screenshot)$" },
    no_anim = true,
})

-- The bar blurs the wallpaper only. The blur reaches past the bar's edge, so windows sliding,
-- fading in or closing right under it made the whole bar flicker.
hl.layer_rule({
    name  = "shell-bar-xray",
    match = { namespace = "^shell$" },
    xray  = true,
})

-- Input devices
hl.device({
    name = "wacom-intuos-bt-m-pen",
    output = mon_right
})

-- Gestures
hl.gesture({
    fingers   = 3,
    direction = "horizontal",
    action    = "workspace",
})

-- Keybindings
hl.bind("SUPER + Q", hl.dsp.exec_cmd(Launch "ghostty"))
-- Rex: the window used last, or a new one if none is open (a plain launch always opens another)
hl.bind("SUPER + R", function()
    local last
    for _, w in ipairs(hl.get_windows({ class = "dev.shuv.rex-rune" })) do
        if last == nil or w.focus_history_id < last.focus_history_id then
            last = w
        end
    end
    if last ~= nil then
        hl.dispatch(hl.dsp.focus({ window = last }))
    else
        hl.dispatch(hl.dsp.exec_cmd(Launch "rex-rune"))
    end
end)
hl.bind("SUPER + C", hl.dsp.window.close())
hl.bind("SUPER + E", hl.dsp.exec_cmd(Launch "dolphin"))
hl.bind("SUPER + P", hl.dsp.window.float({ action = "toggle" }))
hl.bind("SUPER + SUPER_L", hl.dsp.exec_cmd("shell msg launcher"), { release = true }) -- app launcher
hl.bind("SUPER + J", hl.dsp.group.toggle())
hl.bind("SUPER + F", hl.dsp.window.fullscreen(0))
hl.bind("SUPER + L", function()
    local ws = hl.get_active_workspace()
    if ws ~= nil then
        local next_layout = ws.tiled_layout == "dwindle" and "scrolling" or "dwindle"
        hl.workspace_rule({ workspace = ws.name, layout = next_layout })
        Debug("Layout (" .. ws.name .. "): " .. next_layout)
    end
end)
hl.bind("SUPER + M", hl.dsp.exec_cmd("shell msg session"))        -- session menu
hl.bind("SUPER + V", hl.dsp.exec_cmd("shell msg clip"))           -- clipboard history
hl.bind("SUPER + N", hl.dsp.exec_cmd("shell msg notifications"))  -- notification history
hl.bind("SUPER + SHIFT + P", hl.dsp.exec_cmd("shell msg op"))     -- 1password
hl.bind("SUPER + SHIFT + C", hl.dsp.exec_cmd("shell msg picker")) -- colour picker
hl.bind("SUPER + D", hl.dsp.exec_cmd("shell msg shelf"))          -- drag shelf
hl.bind("SUPER + SHIFT + D", hl.dsp.exec_cmd("shell msg paste"))  -- clipboard onto the shelf

hl.bind("SUPER + left", hl.dsp.focus({ direction = "left" }))
hl.bind("SUPER + right", hl.dsp.focus({ direction = "right" }))
hl.bind("SUPER + up", hl.dsp.focus({ direction = "up" }))
hl.bind("SUPER + down", hl.dsp.focus({ direction = "down" }))

for i = 1, 10 do
    local key = i % 10
    hl.bind("SUPER + " .. key, hl.dsp.focus({ workspace = i }))
    hl.bind("SUPER + SHIFT + " .. key, hl.dsp.window.move({ workspace = i }))
end

hl.bind("SUPER + S", hl.dsp.workspace.toggle_special("magic"))
hl.bind("SUPER + SHIFT + S", hl.dsp.window.move({ workspace = "special:magic" }))

hl.bind("SUPER + mouse_down", hl.dsp.focus({ workspace = "e-1" }))
hl.bind("SUPER + mouse_up", hl.dsp.focus({ workspace = "e+1" }))

hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true })

hl.bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd(Launch "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%+"),
    { locked = true, repeating = true })
hl.bind("XF86AudioLowerVolume", hl.dsp.exec_cmd(Launch "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"),
    { locked = true, repeating = true })
hl.bind("XF86AudioMute", hl.dsp.exec_cmd(Launch "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"),
    { locked = true, repeating = true })
hl.bind("XF86AudioMicMute", hl.dsp.exec_cmd(Launch "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"),
    { locked = true, repeating = true })
hl.bind("XF86MonBrightnessUp", hl.dsp.exec_cmd(Launch "brightnessctl -e4 -n2 set 5%+"),
    { locked = true, repeating = true })
hl.bind("XF86MonBrightnessDown", hl.dsp.exec_cmd(Launch "brightnessctl -e4 -n2 set 5%-"),
    { locked = true, repeating = true })

-- To the player the shell's now-playing card shows, so the keys and the card agree.
hl.bind("XF86AudioNext", hl.dsp.exec_cmd("shell msg next"), { locked = true })
hl.bind("XF86AudioPause", hl.dsp.exec_cmd("shell msg play-pause"), { locked = true })
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd("shell msg play-pause"), { locked = true })
hl.bind("XF86AudioPrev", hl.dsp.exec_cmd("shell msg previous"), { locked = true })

hl.bind("PRINT", hl.dsp.exec_cmd("shell msg screenshot"))                        -- capture overlay, selection
hl.bind("SUPER + PRINT", hl.dsp.exec_cmd("shell msg screenshot-window"))         -- capture overlay, window mode
hl.bind("SUPER + SHIFT + PRINT", hl.dsp.exec_cmd("shell msg screenshot-screen")) -- capture overlay, screen mode
