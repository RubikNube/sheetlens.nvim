local M = {}
local root = vim.fn.fnamemodify(debug.getinfo(1, "S").source:sub(2), ":p:h:h:h")

function M.start(path, executable)
  local bin = executable or (root .. "/target/release/sheetlens")
  if vim.fn.executable(bin) ~= 1 then
    error("Missing " .. bin .. ". Run cargo build --release in " .. root, 0)
  end

  local partial, diagnostic, replies, exited = {}, "", {}, false
  local id = 0
  local job = vim.fn.jobstart({ bin }, {
    on_stdout = function(_, lines)
      for i, line in ipairs(lines) do
        if i > 1 then
          local ok, msg =
            pcall(vim.json.decode, table.concat(partial), { luanil = { object = true } })
          if ok and msg and msg.id then
            replies[msg.id] = msg
          end
          partial = {}
        end
        table.insert(partial, line)
      end
    end,
    on_stderr = function(_, lines)
      diagnostic = (diagnostic .. table.concat(lines, "\n")):sub(-2048)
    end,
    on_exit = function()
      exited = true
    end,
  })
  if job <= 0 then
    error("Could not start " .. bin, 0)
  end

  local session = {}
  function session.close()
    if not exited then
      pcall(vim.fn.chanclose, job, "stdin")
    end
  end

  -- Serialize edits and wait for confirmation before returning from BufWriteCmd.
  function session.call(op, params)
    id = id + 1
    local current = id
    local q = params or {}
    q.id, q.op = id, op
    if exited or vim.fn.chansend(job, vim.json.encode(q) .. "\n") == 0 then
      error("SheetLens stopped. " .. diagnostic, 0)
    end
    vim.wait(120000, function()
      return replies[current] ~= nil or exited
    end, 5)
    local reply = replies[current]
    replies[current] = nil
    if not reply then
      error(
        "SheetLens interrupted or stopped. Check the workbook before reloading. " .. diagnostic,
        0
      )
    end
    if reply.error then
      error(reply.error, 0)
    end
    return reply.result
  end

  local ok, info = pcall(session.call, "open", { path = path })
  if not ok then
    session.close()
    error(info, 0)
  end
  session.info = info
  return session
end

return M
