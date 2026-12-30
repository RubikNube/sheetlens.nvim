local grid = require("sheetlens.grid")
local selection = require("sheetlens.selection")
local M = {}

-- Shared by all workbooks in this Neovim instance. Never deserialize register
-- text as a typed snapshot, even when it happens to contain valid JSON.
local snapshots = {}

local function register()
  local reg = vim.v.register
  if reg == "+" or reg == "*" then
    if vim.fn.has("clipboard") == 0 then
      error("System clipboard unavailable", 0)
    end
  elseif reg == '"' then
    -- Without a provider Neovim resolves the default register to unnamed,
    -- but still identifies explicit + and * requests above.
    local options = vim.opt.clipboard:get()
    if
      (vim.tbl_contains(options, "unnamedplus") or vim.tbl_contains(options, "unnamed"))
      and vim.fn.has("clipboard") == 0
    then
      vim.notify_once(
        "SheetLens: no clipboard provider, using the internal clipboard",
        vim.log.levels.WARN
      )
      return "internal"
    end
  elseif not reg:match("^[a-zA-Z]$") then
    error("Unsupported SheetLens register: " .. reg, 0)
  end
  return reg
end

function M.copy(s)
  local reg = register()
  local range = selection.bounds(s)
  local data =
    s.call("copy_range", { addr = grid.address(range), rows = range.rows, cols = range.cols })
  if reg ~= "internal" then
    if vim.fn.setreg(reg, data.text, "v") ~= 0 then
      error("Could not write register " .. reg, 0)
    end
  end
  -- Uppercase named registers append, so the resulting text has no single snapshot.
  if reg:match("^[A-Z]$") then
    snapshots[reg:lower()] = nil
  else
    snapshots[reg] = data
  end
  selection.copied(s, range)
end

function M.paste(s)
  local reg = register():lower()
  local data = snapshots[reg]
  local request = {}
  if reg == "internal" then
    if not data then
      error("Copy a cell first", 0)
    end
    request.snapshot = data.snapshot
  else
    local text = vim.fn.getreg(reg)
    if data and text == data.text then
      request.snapshot = data.snapshot
    else
      snapshots[reg] = nil
      if text == "" then
        return
      end
      request.text = text
    end
  end
  local range = selection.bounds(s)
  if s.anchor then
    request.addr, request.rows, request.cols = grid.address(range), range.rows, range.cols
  end
  s.call("paste_range", request)
  selection.finish(s)
  s.goto_cell({ range.row, range.col })
end

return M
