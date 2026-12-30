local grid = require("sheetlens.grid")
local selection = require("sheetlens.selection")
local M = {}

local function selected(s)
  if not s.anchor then
    error("Select a rectangle with v or Ctrl-v before sorting", 0)
  end
  local range = selection.bounds(s)
  if range.rows * range.cols > 100000 then
    error("Select at most 100,000 cells", 0)
  end
  return range
end

local function apply(s, range, column, direction, header)
  s.call("sort_range", {
    addr = grid.address(range),
    rows = range.rows,
    cols = range.cols,
    column = column,
    direction = direction,
    header = header,
  })
  selection.finish(s)
  s.draw()
end

function M.command(s, args)
  local range = selected(s)
  local label = (args[1] or ""):upper()
  local direction = (args[2] or ""):lower()
  if not label:match("^[A-Z][A-Z]?[A-Z]?$") or (direction ~= "asc" and direction ~= "desc")
    or (args[3] and args[3]:lower() ~= "header") or args[4] then
    error("Usage: SheetLensSort {column} asc|desc [header]", 0)
  end
  local column = 0
  for ch in label:gmatch(".") do
    column = column * 26 + ch:byte() - 64
  end
  apply(s, range, column, direction, args[3] ~= nil)
end

function M.prompt(s)
  local range, anchor = selected(s), s.anchor
  local current = s.positions[s.sheet].col
  local columns = { current }
  for col = range.col, range.right do
    if col ~= current then
      table.insert(columns, col)
    end
  end
  vim.ui.select(columns, { prompt = "Sort by column", format_item = grid.column }, function(column)
    if not column then return end
    vim.ui.select({ "Ascending", "Descending" }, { prompt = "Sort order" }, function(order)
      if not order then return end
      vim.ui.select({ "Sort all rows", "Keep first row fixed" }, { prompt = "Header" }, function(choice)
        if not choice then return end
        if vim.api.nvim_get_current_buf() ~= s.buf or anchor ~= s.anchor
          or not vim.deep_equal(range, selection.bounds(s)) then
          vim.notify("Selection changed, sort cancelled", vim.log.levels.WARN)
          return
        end
        local direction = order == "Ascending" and "asc" or "desc"
        local ok, err = pcall(apply, s, range, column, direction, choice == "Keep first row fixed")
        if not ok then
          vim.notify(tostring(err), vim.log.levels.WARN)
        end
      end)
    end)
  end)
end

return M
