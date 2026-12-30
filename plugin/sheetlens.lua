if vim.g.loaded_sheetlens then
  return
end
vim.g.loaded_sheetlens = true
local lens = require("sheetlens")
if not lens.configured then
  lens.setup()
end
vim.api.nvim_create_user_command("SheetLens", function(args)
  lens.explicit(args.args)
end, { nargs = 1, complete = "file" })
for name, link in pairs({
  Header = "Title",
  Axis = "IncSearch",
  Cell = "Visual",
  Selection = "Visual",
  Yank = "IncSearch",
  Formula = "String",
}) do
  vim.api.nvim_set_hl(0, "SheetLens" .. name, { default = true, link = link })
end
