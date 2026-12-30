local function run()
  vim.g.loaded_clipboard_provider = 0
  vim.o.clipboard = "unnamedplus"
  local messages = {}
  vim.notify = function(msg)
    table.insert(messages, msg)
  end
  local function keys(s)
    vim.api.nvim_feedkeys(s, "xt", false)
  end
  keys("yyj")
  assert(not vim.bo.modified)
  keys('"+p')
  assert(not vim.bo.modified)
  keys("p")
  assert(vim.bo.modified)
  assert(vim.fn.getline(3):find("München"))
  assert(table.concat(messages):find("internal clipboard"), vim.inspect(messages))
  assert(table.concat(messages):find("System clipboard unavailable"))
end
local ok, err = xpcall(run, debug.traceback)
if not ok then
  io.stderr:write(err, "\n")
  vim.cmd("cquit 1")
end
vim.cmd("qa!")
