local api = vim.api
local backend = require("sheetlens.backend")
local grid = require("sheetlens.grid")
local clipboard = require("sheetlens.clipboard")
local selection = require("sheetlens.selection")
local sort = require("sheetlens.sort")
local editor = require("sheetlens.editor")
local M = {}
local group = api.nvim_create_augroup("SheetLens", { clear = true })
local defaults = {
  auto_open = true,
  formula_bar = true,
  sheet_bar = true,
  backup = true,
  clipboard = { highlight_on_yank = true, highlight_duration = 200 },
  grid = {
    column_width = 14,
    max_column_width = 40,
    show_row_numbers = true,
    show_column_headers = true,
    highlight_active_cell = true,
  },
  keymaps = {
    edit = "<CR>",
    insert = "i",
    replace = "c",
    clear = "dd",
    copy = "yy",
    select = "v",
    select_block = "<C-v>",
    copy_selection = "y",
    cancel_selection = "<Esc>",
    paste = "p",
    sort = "gS",
    next_sheet = "L",
    prev_sheet = "H",
    select_sheet = "gs",
    undo = "u",
    redo = "<C-r>",
    left = "h",
    right = "l",
    up = "k",
    down = "j",
    first = "gg",
    last = "G",
    row_start = "0",
    row_end = "$",
    search = "/",
    next_match = "n",
    help = "?",
  },
}
local config = vim.deepcopy(defaults)

local function mappings(s)
  local keys, help = s.config.keymaps, {}
  local function map(name, fn, end_selection)
    local key = keys[name]
    if not key then
      return
    end
    table.insert(help, key .. "  " .. name:gsub("_", " "))
    vim.keymap.set("n", key, function()
      if end_selection and s.anchor then
        selection.finish(s)
        s.draw()
      end
      local ok, err = pcall(fn)
      if not ok then
        vim.notify(tostring(err), vim.log.levels.WARN)
      end
    end, { buffer = s.buf, silent = true, desc = "SheetLens " .. name })
  end
  local function move(dr, dc)
    local p = s.positions[s.sheet]
    local r, c = p.row + dr * vim.v.count1, p.col + dc * vim.v.count1
    for _, area in ipairs(s.merges or {}) do
      local a, b = area[1], area[2]
      if a[1] <= r and r <= b[1] and a[2] <= c and c <= b[2] then
        if p.row == a[1] and p.col == a[2] then
          if dr > 0 then
            r = b[1] + 1
          end
          if dc > 0 then
            c = b[2] + 1
          end
        else
          r, c = a[1], a[2]
        end
      end
    end
    s.goto_cell({ r, c })
  end
  map("left", function()
    move(0, -1)
  end)
  map("right", function()
    move(0, 1)
  end)
  map("up", function()
    move(-1, 0)
  end)
  map("down", function()
    move(1, 0)
  end)
  for key, op in pairs({ first = "first", last = "last", row_start = "left", row_end = "right" }) do
    map(key, function()
      s.goto_cell(s.call(op).pos)
    end)
  end
  map("edit", function()
    editor.open(s)
  end, true)
  map("insert", function()
    editor.open(s)
  end, true)
  map("replace", function()
    editor.open(s, true)
  end, true)
  local function copy()
    clipboard.copy(s)
  end
  local function toggle()
    selection.toggle(s, copy)
  end
  map("select", toggle)
  map("select_block", toggle)
  map("copy", copy)
  map("clear", function()
    s.call("clear_cell")
    s.draw()
  end, true)
  map("sort", function()
    sort.prompt(s)
  end)
  map("paste", function()
    clipboard.paste(s)
  end)
  for _, name in ipairs({ "copy_selection", "cancel_selection" }) do
    if keys[name] then
      table.insert(help, keys[name] .. "  " .. name:gsub("_", " "))
    end
  end
  for _, op in ipairs({ "undo", "redo" }) do
    map(op, function()
      local result = s.call(op)
      s.sheet = result.sheet + 1
      s.goto_cell(result.pos)
    end, true)
  end
  local function cycle(step)
    selection.finish(s)
    s.sheet = (s.sheet - 1 + step) % #s.session.info.sheets + 1
    s.draw()
  end
  map("next_sheet", function()
    cycle(1)
  end)
  map("prev_sheet", function()
    cycle(-1)
  end)
  map("select_sheet", s.select_sheet)
  local function search()
    if s.query and s.query ~= "" then
      s.goto_cell(s.call("search", { text = s.query }).pos)
    end
  end
  map("search", function()
    s.query = vim.fn.input("/")
    search()
  end)
  map("next_match", search)
  map("help", function()
    vim.notify(table.concat(help, "\n"))
  end)
end

local function open(buf)
  local path = api.nvim_buf_get_name(buf)
  local s = { buf = buf, config = config }
  local bo = vim.bo[buf]
  bo.buftype, bo.bufhidden, bo.swapfile = "acwrite", "unload", false
  bo.undolevels, bo.modifiable, bo.modeline = -1, false, false
  api.nvim_clear_autocmds({ group = group, buffer = buf })
  local function autocmd(event, callback)
    api.nvim_create_autocmd(event, { group = group, buffer = buf, callback = callback })
  end
  autocmd("BufWriteCmd", function(ev)
    if not s.session or ev.match ~= path then
      error("SheetLens can only write the open workbook")
    end
    s.call("save", { backup = s.config.backup })
    bo.modified = false
    s.draw()
  end)
  autocmd("BufUnload", function()
    selection.finish(s)
    if s.session then
      s.session.close()
    end
  end)
  local function load()
    local session = backend.start(path, s.config.backend)
    if s.session then
      s.session.close()
    end
    selection.finish(s)
    s.session, s.sheet, s.positions, s.viewport = session, 1, {}, nil
    for i in ipairs(session.info.sheets) do
      s.positions[i] = { top = 1, left = 1, row = 1, col = 1 }
    end
    if session.info.readonly then
      vim.notify(session.info.readonly, vim.log.levels.WARN)
    end
  end
  load()
  function s.addr()
    return grid.address(s.positions[s.sheet])
  end
  function s.call(op, params)
    params = params or {}
    params.addr, params.sheet = params.addr or s.addr(), s.sheet - 1
    local result = s.session.call(op, params)
    if result.dirty ~= nil then
      if op ~= "get_range" then
        s.viewport = nil
      end
      bo.modified = result.dirty
    end
    return result
  end
  function s.draw()
    grid.draw(s)
  end
  function s.goto_cell(at)
    local p = s.positions[s.sheet]
    p.row = math.max(1, math.min(1048576, at[1]))
    p.col = math.max(1, math.min(16384, at[2]))
    s.draw()
  end
  function s.select_sheet()
    selection.finish(s)
    s.draw()
    vim.ui.select(s.session.info.sheets, { prompt = "Worksheet" }, function(_, i)
      if i and api.nvim_buf_is_loaded(buf) then
        s.sheet = i
        s.draw()
      end
    end)
  end
  local function enter()
    local win = vim.fn.bufwinid(buf)
    if win == -1 then
      return
    end
    local wo = vim.wo[win][0]
    wo.number, wo.relativenumber, wo.wrap, wo.signcolumn = false, false, false, "no"
    wo.scrolloff, wo.sidescrolloff = 0, 0
    wo.foldcolumn, wo.foldenable, wo.list, wo.cursorline = "0", false, false, false
    s.draw()
  end
  autocmd("BufWinEnter", enter)
  autocmd("WinResized", function()
    if vim.fn.bufwinid(buf) ~= -1 then
      s.draw()
    end
  end)
  local function command(name, fn, opts)
    api.nvim_buf_create_user_command(buf, "SheetLens" .. name, fn, opts or {})
  end
  command("Sort", function(args)
    sort.command(s, args.fargs)
  end, { nargs = "+" })
  command("Sheets", s.select_sheet)
  command("Goto", function(args)
    local col, row = args.args:upper():match("^([A-Z]+)(%d+)$")
    local c = 0
    for ch in (col or ""):gmatch(".") do
      c = c * 26 + ch:byte() - 64
    end
    if not row or tonumber(row) < 1 or tonumber(row) > 1048576 or c > 16384 then
      error("Invalid cell address")
    end
    s.goto_cell({ tonumber(row), c })
  end, { nargs = 1 })
  command("Reload", function(args)
    if bo.modified and not args.bang then
      error("Unsaved changes. Use :SheetLensReload! to discard them")
    end
    load()
    s.draw()
  end, { bang = true })
  command("Info", function()
    vim.notify(
      path
        .. "\n"
        .. table.concat(s.session.info.sheets, ", ")
        .. "\n"
        .. s.addr()
        .. "  "
        .. s.call("get_cell").raw
    )
  end)
  mappings(s)
  bo.filetype = "sheetlens"
  enter()
end

local pattern = "*.[xX][lL][sS][xX]"
local removed = {}
local function unregister()
  api.nvim_clear_autocmds({ group = group, event = "BufReadCmd", pattern = pattern })
  for _, ac in ipairs(removed) do
    api.nvim_create_autocmd("BufReadCmd", {
      group = ac.group,
      pattern = ac.pattern,
      desc = ac.desc,
      callback = ac.callback,
      command = not ac.callback and ac.command or nil,
    })
  end
  removed = {}
end

local function register()
  -- Load the built-in first so its archive pattern can be removed in isolation.
  vim.cmd("runtime plugin/zip.lua")
  vim.cmd("runtime plugin/zipPlugin.vim")
  for _, name in ipairs({ "nvim.zip", "zip" }) do
    if vim.fn.exists("#" .. name) == 1 then
      local filter = { group = name, event = "BufReadCmd", pattern = "*.xlsx" }
      vim.list_extend(removed, api.nvim_get_autocmds(filter))
      api.nvim_clear_autocmds(filter)
    end
  end
  api.nvim_clear_autocmds({ group = group, event = "BufReadCmd", pattern = pattern })
  api.nvim_create_autocmd("BufReadCmd", {
    group = group,
    pattern = pattern,
    callback = function(ev)
      open(ev.buf)
    end,
  })
end

function M.setup(opts)
  config = vim.tbl_deep_extend("force", vim.deepcopy(defaults), opts or {})
  if config.auto_open then
    register()
  else
    unregister()
  end
  M.configured = true
end

function M.explicit(path)
  if not config.auto_open then
    register()
  end
  local ok, err = pcall(vim.cmd.edit, vim.fn.fnameescape(path))
  if not config.auto_open then
    unregister()
  end
  if not ok then
    error(err, 0)
  end
end

return M
