# H4a preview reference shots (coordinator, preview-keys.cjs, 1600x1000; Hub opened from the rail, pointer parked)
- H4a-range-preview.png: keys `j Space v j j`. Status: `Recent · 5 of 13 · Range · 4 marked`. No toast.
- H4a-cut-preview.png: keys `j Space v j j Escape x`. Status: `Recent · 5 of 13 · 4 cut`. Toast: `Cut 4 canvases: go to a collection and press p`.
- H4a-archive-refused-preview.png: keys `Space Space Space d d` (rows 1-3 all have a status pill). Status: `Recent · 4 of 13 · 3 marked`. Toast: `Chat is running, can't archive` (nothing archived; marks kept).
- H4a-archive-toast-preview.png: keys `j j Space Space Space d d` (rows 3-5: one running, two idle). Status: `Recent · 6 of 11` (marks cleared). Toast: `Archived 2 canvases, 1 running kept`. Note: refused + marks KEPT when all refused; marks cleared when some archived.
Script: `node target-port-run/bin/preview-keys.cjs <playwright-core dir> <out.png> "<keys>"` (playwright-core at ~/.npm/_npx/d71ea5ed3eabc9b3/node_modules/playwright-core).
