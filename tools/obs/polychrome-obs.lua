-- Polychrome OBS script: shows OBS's recording / streaming state on your
-- keyboard's indicator light (logo or Scroll Lock key).
--
-- Install: OBS > Tools > Scripts > "+" > pick this file. Nothing else is
-- needed; it uses OBS's built-in Lua.
--
-- Once a second it writes the state to %TEMP%\polychrome-obs.txt, which
-- Polychrome reads. Removing the script stops the indicator within seconds.

obs = obslua

local path = (os.getenv("TEMP") or ".") .. "/polychrome-obs.txt"

local function b(v)
  if v then return "1" else return "0" end
end

local function write_state()
  local f = io.open(path, "w")
  if f == nil then return end
  f:write("time=" .. os.time() .. "\n")
  f:write("streaming=" .. b(obs.obs_frontend_streaming_active()) .. "\n")
  f:write("recording=" .. b(obs.obs_frontend_recording_active()) .. "\n")
  f:write("paused=" .. b(obs.obs_frontend_recording_paused()) .. "\n")
  f:write("replay=" .. b(obs.obs_frontend_replay_buffer_active()) .. "\n")
  f:close()
end

function script_description()
  return "Sends OBS's recording and streaming state to Polychrome (RGB lighting)."
end

function script_load(settings)
  obs.timer_add(write_state, 1000)
  write_state()
end

function script_unload()
  obs.timer_remove(write_state)
  os.remove(path)
end
