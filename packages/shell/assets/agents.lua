-- Prints what the desktop shell shows of this Rex server, as a line of JSON whenever it changes:
-- the terminals where Claude Code reports a status, and whether a Rex app is connected.
-- Run by src/services/agents.rs with `rex do --all`.

local TERMINAL = "com.superlogical.terminal"

local function ask(method, session, block)
  return rex.call(TERMINAL .. "." .. method, { session_id = session, block_id = block }) or {}
end

-- The status Claude Code reported last in a terminal (its root record), if it runs there.
local function status(session, block)
  for _, r in ipairs(ask("program_status", session, block).records or {}) do
    if r.id == nil and r.app == "claude-code" then return r end
  end
end

local last

local function show()
  local listed, err = rex.call("session.list")
  if err ~= nil then error(err, 0) end
  local out = { app = false, agents = {} }
  for _, c in ipairs((rex.call("client.list") or {}).clients or {}) do
    if c.info and c.info.kind == "app" then out.app = true end
  end
  for _, s in ipairs(listed.sessions or {}) do
    local blocks = rex.call("session.list_blocks", { session_id = s.session_id }) or {}
    for _, b in ipairs(blocks.blocks or {}) do
      local r = b.creator_name == TERMINAL and status(s.session_id, b.block_id)
      if r then
        out.agents[#out.agents + 1] = {
          session = s.session_id,
          window = b.window_id,
          block = b.block_id,
          state = r.state,
          -- What it waits for (what it's doing otherwise, which changes all the time)
          msg = r.state == "blocked" and r.msg or nil,
          title = ask("title", s.session_id, b.block_id).title,
          cwd = (ask("process", s.session_id, b.block_id).foreground or {}).cwd,
        }
      end
    end
  end
  -- An empty table would be written as an object
  if #out.agents == 0 then out.agents = nil end
  local text = rex.json.encode(out)
  if text ~= last then
    last = text
    print(text)
    io.stdout:flush()
  end
end

-- One look for a burst of events, without waiting for the burst to end.
local pending
local function soon()
  if not (pending and pending:active()) then pending = rex.after(0.3, show) end
end

for _, event in ipairs({
  "session_created", "session_destroyed", "block_created", "block_closed",
  "client_joined", "client_left",
  "terminal.program_status_changed", "terminal.program_status_removed",
  "terminal.title_changed", "terminal.process_changed", "terminal.child_exited",
}) do
  rex.on(event, soon)
end

show()
