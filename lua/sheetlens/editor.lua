local api = vim.api
local M = {}

function M.open(s, replace)
  local cell = s.call("get_cell")
  if cell.locked then
    error(cell.locked, 0)
  end
  local initial = replace and "" or cell.input
  local buf = api.nvim_create_buf(false, true)
  vim.bo[buf].bufhidden = "wipe"
  local lines = vim.split(initial, "\n", { plain = true })
  api.nvim_buf_set_lines(buf, 0, -1, false, lines)
  local win = api.nvim_open_win(buf, true, {
    relative = "editor",
    border = "rounded",
    title = " " .. s.addr() .. " ",
    row = math.max(0, vim.o.lines - 9),
    col = 1,
    width = math.max(1, math.min(88, vim.o.columns - 5)),
    height = math.min(5, #lines + 1),
  })
  local function finish(commit)
    if commit then
      local text = table.concat(api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
      if text ~= cell.input or replace then
        local ok, err = pcall(s.call, "set_cell", { text = text })
        if not ok then
          vim.notify(err, vim.log.levels.ERROR)
          return
        end
      end
    end
    vim.cmd.stopinsert()
    api.nvim_win_close(win, true)
    s.draw()
  end
  for key, commit in pairs({ ["<CR>"] = true, ["<Esc>"] = false }) do
    vim.keymap.set({ "n", "i" }, key, function()
      finish(commit)
    end, { buffer = buf, nowait = true })
  end
  api.nvim_win_set_cursor(win, { #lines, #lines[#lines] })
  vim.cmd.startinsert({ bang = true })
end

return M
