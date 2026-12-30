local M = {}

-- Selection coordinates belong to the worksheet, independent of scrolling.
function M.bounds(s)
  local p = s.positions[s.sheet]
  local a = s.anchor or p
  local top, left = math.min(a.row, p.row), math.min(a.col, p.col)
  local bottom, right = math.max(a.row, p.row), math.max(a.col, p.col)
  return {
    row = top,
    col = left,
    bottom = bottom,
    right = right,
    rows = bottom - top + 1,
    cols = right - left + 1,
    sheet = s.sheet,
  }
end

function M.finish(s)
  if s.anchor then
    s.anchor = nil
    vim.api.nvim_buf_call(s.buf, function()
      for key, previous in pairs(s.selection_keys) do
        vim.keymap.del("n", key, { buffer = s.buf })
        if previous.buffer == 1 then
          vim.fn.mapset("n", false, previous)
        end
      end
    end)
    s.selection_keys = nil
  end
  s.yank = nil
end

function M.toggle(s, copy)
  if s.anchor then
    M.finish(s)
  else
    local p, keys = s.positions[s.sheet], s.config.keymaps
    s.anchor, s.selection_keys, s.yank = { row = p.row, col = p.col }, {}, nil
    local function bind(key, fn)
      if not key then
        return
      end
      s.selection_keys[key] = vim.fn.maparg(key, "n", false, true)
      vim.keymap.set("n", key, fn, { buffer = s.buf, silent = true, nowait = true })
    end
    bind(keys.copy_selection, function()
      local ok, err = pcall(copy)
      if not ok then
        vim.notify(tostring(err), vim.log.levels.WARN)
      end
    end)
    bind(keys.cancel_selection, function()
      M.finish(s)
      s.draw()
    end)
  end
  s.draw()
end

function M.copied(s, range)
  M.finish(s)
  local opts = s.config.clipboard
  if opts.highlight_on_yank and opts.highlight_duration > 0 then
    s.yank = range
    vim.defer_fn(function()
      if s.yank == range and vim.api.nvim_buf_is_loaded(s.buf) then
        s.yank = nil
        s.draw()
      end
    end, opts.highlight_duration)
  end
  s.draw()
end

return M
