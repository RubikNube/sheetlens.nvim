local api = vim.api
local function keys(s)
  api.nvim_feedkeys(api.nvim_replace_termcodes(s, true, false, true), "xt", false)
end

local function contents()
  return table.concat(api.nvim_buf_get_lines(0, 0, -1, false), "\n")
end

local function run()
  assert(not pcall(vim.cmd, "SheetLensSort B asc"))
  keys("v3jl")
  assert(not pcall(vim.cmd, "SheetLensSort C asc"))
  vim.ui.select = function(_, _, cb) cb(nil) end
  keys("gS")
  assert(contents():find("SELECT") and not vim.bo.modified)
  local answers = { 1, 2, 2 }
  vim.ui.select = function(items, _, cb)
    cb(items[table.remove(answers, 1)])
  end
  keys("gS")
  assert(#answers == 0 and not contents():find("SELECT") and vim.bo.modified, contents())
  assert(contents():find("B4  1", 1, true), contents())
  keys("u")
  assert(not vim.bo.modified)
  vim.cmd("SheetLensGoto B4")
  keys("<C-v>3kh")
  vim.cmd("SheetLensSort B asc header")
  assert(vim.bo.modified and not contents():find("SELECT"))
  vim.cmd.write()
end

local ok, err = xpcall(run, debug.traceback)
if not ok then
  io.stderr:write(err, "\n")
  vim.cmd("cquit 1")
end
vim.cmd("qa!")
