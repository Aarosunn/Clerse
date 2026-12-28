/* Clerse main menu, ported one to one from the GPUI app (crates/clerse-ui/src/views/menu/*.rs,
   menu_fixtures.rs, menu_live.rs). Exposes window.ClerseMenu = { open(screen), close() }.
   Plain data arrays + small render functions that return HTML strings; no dependencies. */
(function () {
  'use strict';

  /* ---------- icons (inline SVG) ---------- */
  var ICONS = {
  // stroke width, inner svg (Lucide, ISC; copied from crates/clerse-theme/assets/icons)
  "archive": ['2.5', "<rect width='20' height='5' x='2' y='3' rx='1' /> <path d='M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8' /> <path d='M10 12h4' />"],
  "book-open": ['2.5', "<path d='M12 7v14' /> <path d='M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z' />"],
  "chevron-down": ['2.5', "<path d='m6 9 6 6 6-6' />"],
  "circle-alert": ['2.5', "<circle cx='12' cy='12' r='10' /> <line x1='12' x2='12' y1='8' y2='12' /> <line x1='12' x2='12.01' y1='16' y2='16' />"],
  "clock": ['2.5', "<circle cx='12' cy='12' r='10' /> <polyline points='12 6 12 12 16 14' />"],
  "corner-down-left": ['2.5', "<polyline points='9 10 4 15 9 20' /> <path d='M20 4v7a4 4 0 0 1-4 4H4' />"],
  "diff": ['2.5', "<path d='M12 3v14' /> <path d='M5 10h14' /> <path d='M5 21h14' />"],
  "file-diff": ['2.5', "<path d='M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z' /> <path d='M9 10h6' /> <path d='M12 13V7' /> <path d='M9 17h6' />"],
  "folder-closed": ['2.5', "<path d='M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z' /> <path d='M2 10h20' />"],
  "plus": ['2.5', "<path d='M5 12h14' /> <path d='M12 5v14' />"],
  "search": ['2.5', "<circle cx='11' cy='11' r='8' /> <path d='m21 21-4.3-4.3' />"],
  "server": ['2.5', "<rect width='20' height='8' x='2' y='2' rx='2' ry='2' /> <rect width='20' height='8' x='2' y='14' rx='2' ry='2' /> <line x1='6' x2='6.01' y1='6' y2='6' /> <line x1='6' x2='6.01' y1='18' y2='18' />"],
  "sun": ['2.5', "<path d='M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z' /> <circle cx='12' cy='12' r='3' />"],
  "terminal-wide": ['2.5', "<rect width='20' height='16' x='2' y='4' rx='3' /> <path d='m6.5 9 3 3-3 3' /> <path d='M12 15h5' />"],
  "wrench": ['2', "<path d='M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z' />"],
  "x": ['2.5', "<path d='M18 6 6 18' /> <path d='m6 6 12 12' />"]
  };
  var MARK = "<svg viewBox='38 38 436 436' fill='currentColor'><path fill='currentColor' fill-rule='evenodd' d='M109.6 237.2C113.9 237.2 119.5 237.3 122.4 239.8C125.4 242.2 126.4 247.8 127.2 252.0C128.0 256.2 127.1 260.8 127.4 265.1C127.7 269.5 128.1 273.9 128.9 278.1C129.6 282.4 132.0 286.7 131.7 290.7C131.5 294.7 130.2 299.7 127.5 302.2C124.7 304.7 119.4 304.5 115.3 305.5C111.1 306.4 106.5 306.5 102.4 307.9C98.3 309.2 94.2 311.2 90.7 313.6C87.1 316.0 83.7 319.1 81.1 322.5C78.5 325.9 76.2 329.8 74.8 333.7C73.4 337.7 72.5 342.0 72.5 346.1C72.6 350.3 73.4 354.7 75.2 358.4C76.9 362.1 79.8 365.8 83.1 368.5C86.4 371.1 90.7 373.1 94.8 374.2C99.0 375.3 103.7 375.4 108.0 375.0C112.3 374.7 116.7 373.4 120.7 371.9C124.8 370.4 128.7 368.3 132.3 365.8C135.8 363.4 138.7 359.9 142.0 357.2C145.4 354.6 148.5 350.6 152.1 350.0C155.8 349.4 160.4 351.4 163.9 353.5C167.3 355.7 169.8 359.8 172.9 362.8C176.0 365.9 179.2 368.7 182.5 371.6C185.7 374.5 189.4 377.0 192.3 380.2C195.2 383.4 199.1 387.1 199.7 390.8C200.3 394.6 197.9 399.2 195.8 402.7C193.7 406.3 189.3 408.6 186.9 412.1C184.4 415.7 182.5 419.8 181.2 424.0C179.9 428.1 179.1 432.5 179.1 436.8C179.1 441.1 179.5 445.8 181.1 449.8C182.6 453.8 185.1 458.0 188.4 460.7C191.6 463.5 196.2 465.5 200.4 466.1C204.5 466.7 209.3 465.7 213.2 464.2C217.2 462.8 220.8 460.1 224.0 457.4C227.2 454.6 230.0 451.3 232.3 447.8C234.7 444.3 236.7 440.4 238.1 436.3C239.4 432.3 238.8 427.4 240.4 423.6C242.1 419.9 244.5 415.5 247.8 413.8C251.2 412.1 256.2 413.2 260.4 413.5C264.6 413.8 268.9 415.1 273.2 415.7C277.5 416.4 281.9 416.9 286.2 417.3C290.5 417.6 294.9 417.9 299.3 417.9C303.6 417.9 308.0 417.7 312.3 417.1C316.7 416.6 321.0 415.7 325.2 414.7C329.4 413.8 333.6 412.5 337.8 411.3C341.9 410.1 346.0 408.7 350.1 407.4C354.3 406.1 358.4 404.2 362.7 403.6C366.9 403.0 371.4 403.6 375.8 403.6C380.2 403.6 384.6 403.8 388.9 403.4C393.2 403.0 398.0 402.9 401.6 401.0C405.2 399.1 408.8 395.6 410.7 391.9C412.6 388.3 413.5 383.3 412.9 379.2C412.3 375.1 409.9 370.4 407.0 367.4C404.1 364.4 399.4 363.0 395.4 361.2C391.4 359.4 387.2 358.1 383.1 356.7C379.0 355.3 374.8 353.8 370.7 352.6C366.6 351.3 362.6 349.4 358.4 349.0C354.3 348.7 350.0 349.5 345.9 350.3C341.7 351.2 337.7 353.2 333.5 354.3C329.3 355.5 325.1 356.4 320.8 357.2C316.5 357.9 312.2 358.6 307.9 358.9C303.6 359.2 299.2 359.3 294.8 359.0C290.5 358.7 286.2 358.2 281.9 357.3C277.7 356.4 273.5 355.1 269.4 353.8C265.3 352.4 261.3 350.8 257.3 349.2C253.4 347.5 249.4 345.7 245.6 343.7C241.8 341.7 237.9 339.6 234.3 337.1C230.7 334.6 227.2 332.0 224.0 329.0C220.9 326.0 217.9 322.7 215.2 319.2C212.6 315.8 210.2 312.1 208.0 308.3C205.8 304.6 203.8 300.7 202.0 296.7C200.1 292.8 198.4 288.8 197.0 284.7C195.6 280.6 194.4 276.4 193.5 272.1C192.7 267.8 192.2 263.5 192.0 259.2C191.8 254.8 192.0 250.5 192.3 246.2C192.7 241.9 193.3 237.6 194.0 233.3C194.7 229.1 195.6 224.9 196.7 220.7C197.7 216.5 198.9 212.3 200.4 208.2C201.9 204.1 203.7 200.1 205.8 196.3C207.9 192.5 210.4 188.8 213.1 185.4C215.8 181.9 218.9 178.8 222.0 175.8C225.2 172.7 228.5 169.9 231.9 167.3C235.4 164.6 238.9 162.1 242.6 159.8C246.3 157.5 250.1 155.3 254.1 153.6C258.1 151.8 262.2 150.4 266.4 149.2C270.6 148.1 274.9 147.4 279.2 146.8C283.5 146.3 287.8 146.1 292.2 146.0C296.5 145.8 300.8 145.9 305.1 146.2C309.4 146.4 313.7 146.7 318.0 147.4C322.3 148.0 326.6 148.9 330.7 150.2C334.9 151.5 339.0 153.2 342.9 155.2C346.8 157.1 350.5 159.5 354.1 161.9C357.6 164.4 360.9 167.3 364.3 170.1C367.6 172.9 370.5 176.4 374.1 178.7C377.6 181.0 381.7 182.9 385.8 184.0C389.9 185.1 394.3 185.6 398.6 185.3C402.8 185.1 407.3 184.3 411.3 182.7C415.3 181.1 419.3 178.7 422.5 175.7C425.7 172.8 428.5 168.9 430.4 165.0C432.2 161.1 433.2 156.4 433.5 152.1C433.7 147.8 432.5 143.5 431.9 139.2C431.2 134.9 428.6 130.0 429.6 126.3C430.7 122.6 435.1 119.6 438.2 116.7C441.4 113.9 445.7 112.0 448.7 109.0C451.8 106.0 454.5 102.4 456.6 98.7C458.7 95.0 460.4 90.9 461.4 86.7C462.4 82.6 463.0 78.2 462.8 74.0C462.6 69.7 461.9 65.2 460.2 61.4C458.4 57.5 455.7 53.5 452.4 50.8C449.0 48.1 444.4 46.2 440.2 45.4C435.9 44.7 431.1 45.2 426.9 46.3C422.7 47.4 418.6 49.5 415.0 51.8C411.4 54.1 408.1 57.1 405.1 60.2C402.2 63.3 399.5 66.8 397.3 70.5C395.1 74.2 394.7 79.1 392.2 82.4C389.7 85.7 386.1 89.5 382.3 90.4C378.5 91.3 373.8 89.0 369.6 87.8C365.5 86.6 361.5 84.7 357.4 83.2C353.3 81.8 349.3 80.3 345.1 79.1C341.0 77.8 336.8 76.5 332.5 75.5C328.3 74.5 324.0 73.7 319.6 73.2C315.3 72.7 310.9 72.5 306.6 72.4C302.2 72.4 297.8 72.8 293.5 73.2C289.1 73.5 284.8 74.0 280.5 74.6C276.2 75.2 271.9 75.8 267.7 76.6C263.4 77.4 259.1 78.2 254.9 79.3C250.7 80.5 246.6 81.8 242.5 83.3C238.5 84.9 234.5 86.6 230.6 88.5C226.6 90.3 222.9 93.4 218.8 94.5C214.7 95.6 209.3 96.7 205.9 95.0C202.5 93.4 200.6 88.4 198.4 84.7C196.1 81.0 195.1 76.5 192.6 72.9C190.1 69.4 186.9 66.0 183.4 63.4C179.9 60.8 175.8 58.7 171.7 57.4C167.6 56.0 163.0 55.2 158.8 55.4C154.6 55.5 150.0 56.4 146.3 58.4C142.6 60.3 138.9 63.4 136.6 66.8C134.3 70.3 132.9 74.9 132.4 79.1C131.9 83.2 132.6 87.8 133.6 91.9C134.7 96.0 136.6 100.0 138.7 103.6C140.9 107.3 143.5 110.8 146.5 113.8C149.4 116.9 153.7 119.0 156.5 122.0C159.3 125.1 162.9 128.5 163.4 132.1C163.9 135.7 161.4 139.8 159.6 143.6C157.8 147.3 154.8 150.8 152.6 154.5C150.5 158.2 148.5 162.1 146.5 166.0C144.5 169.9 143.6 174.8 140.8 177.8C138.0 180.7 133.6 183.6 129.8 183.8C126.1 184.0 122.1 180.5 118.2 178.7C114.4 177.0 110.6 174.5 106.5 173.1C102.5 171.8 98.2 171.0 93.9 170.6C89.7 170.2 85.3 170.2 81.1 170.7C76.9 171.2 72.5 172.0 68.6 173.6C64.6 175.2 60.5 177.3 57.3 180.2C54.2 183.1 51.3 187.1 49.7 191.1C48.2 195.1 47.8 200.0 48.2 204.2C48.7 208.5 50.5 212.8 52.6 216.6C54.7 220.3 57.6 223.8 60.7 226.7C63.9 229.7 67.6 232.3 71.4 234.3C75.2 236.3 79.5 237.8 83.7 238.7C87.9 239.6 92.4 239.9 96.7 239.6C101.0 239.4 105.3 237.1 109.6 237.2Z'/><path fill='currentColor' d='M336.0 215.5C331.7 214.9 327.1 215.9 322.7 216.0C318.2 216.0 313.8 215.6 309.3 215.6C304.8 215.7 299.9 214.9 295.9 216.5C292.0 218.1 287.7 221.6 285.6 225.3C283.5 229.0 283.7 234.2 283.4 238.6C283.1 243.1 283.8 247.6 283.9 252.1C284.0 256.6 283.4 261.2 283.9 265.5C284.5 269.9 284.8 275.0 287.1 278.4C289.4 281.9 293.7 284.9 297.7 286.3C301.7 287.7 306.5 286.7 311.0 286.8C315.4 286.8 319.9 286.6 324.4 286.6C328.8 286.7 333.4 288.0 337.7 287.3C342.1 286.6 347.1 285.4 350.3 282.7C353.5 279.9 355.8 275.0 356.9 270.8C357.9 266.5 356.8 261.7 356.7 257.2C356.6 252.7 356.5 248.2 356.4 243.7C356.2 239.3 357.2 234.4 355.9 230.3C354.6 226.3 351.9 221.7 348.6 219.3C345.3 216.8 340.4 216.0 336.0 215.5Z'/></svg>";
  /* sidebar toggle chevrons */
  ICONS['chev-l'] = ['1.75', "<path d='m15 18-6-6 6-6'/>"]; ICONS['chev-r'] = ['1.75', "<path d='m9 18 6-6-6-6'/>"];
  ICONS.refresh = ['2.5', "<path d='M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8'/><path d='M21 3v5h-5'/>"];
  ICONS.message = ['2.5', "<path d='M7.9 20A9 9 0 1 0 4 16.1L2 22Z'/>"];
  ICONS.gauge = ['2', "<path d='m12 14 4-4'/><path d='M3.34 19a10 10 0 1 1 17.32 0'/>"];
  ICONS.coins = ['2', "<circle cx='8' cy='8' r='6'/><path d='M18.09 10.37A6 6 0 1 1 10.34 18'/><path d='M7 6h1v4'/><path d='m16.71 13.88.7.71-2.82 2.82'/>"];
  function ic(name, size, style) {
    var d = ICONS[name];
    if (!d) return '';
    var s = size || 15;
    return '<svg width="' + s + '" height="' + s + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="' + d[0] +
      '" stroke-linecap="round" stroke-linejoin="round"' + (style ? ' style="' + style + '"' : '') + '>' + d[1] + '</svg>';
  }
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;'); }

  /* ---------- small html helpers ---------- */
  // Agents as monochrome marks (drawn by hand, simplified): Claude Code = 12 tapered rays, Codex CLI = a six-fold interlocking knot.
  var AGENT_SVG = {
    'Claude Code': "<path fill='currentColor' d='m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z'/>",
    'Codex CLI': "<path fill='currentColor' fill-rule='evenodd' clip-rule='evenodd' d='M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z'/>"
  };
  /* provider app icons in colour: the owner's design/icons SVGs (deck copies; Codex without its white tile). Settings > Usage and Cost draw them */
  var PICON = { claude: 'icons/icon-claude.svg', codex: 'icons/icon-codex.svg?v=3', agy: 'icons/icon-antigravity.svg' };
  function pic(k, z) { return '<img class="pic" src="' + PICON[k] + '" width="' + (z || 14) + '" height="' + (z || 14) + '" alt="">'; }
  function agentIcon(name, size) {
    var k = name === 'Claude Code' ? 'claude' : 'codex', z = size || 13;
    return '<span class="cm-ag ' + k + '" title="' + esc(name) + '"><svg width="' + z + '" height="' + z + '" viewBox="0 0 24 24">' + AGENT_SVG[name] + '</svg></span>';
  }
  /* Owner 2026-12-02: a workspace is not one agent. Its row shows only its main agent's mark; the selected row pops the other agents used in it out beside the name (no stacked marks). */
  function agentsPop(others) {
    if (!others || !others.length) return '';
    return '<span class="cm-agx" title="Also used here: ' + esc(others.join(', ')) + '">' + others.map(function (a) { return agentIcon(a, 13); }).join('') + '</span>';
  }
  /* The canvas header's status pill (waiting.html #demo-meta): live = breathing dot, ask = orange; idle = no pill. */
  var T0 = {};
  function pillText(kind, sec, key) {
    if (!T0[key]) T0[key] = Date.now();
    var el = Math.floor((Date.now() - T0[key]) / 1000);
    if (kind === 'ask') return Math.max(0, sec - el) + ' s';
    var t = sec + el;
    return clk(t);
  }
  function clk(t) { return Math.floor(t / 60) + ':' + ('0' + t % 60).slice(-2); }   /* m:ss from seconds, or h:mm from minutes */
  function pill(state, label, sec, key) {
    var kind = state === 'waiting' ? 'ask' : 'live';
    return '<span class="cm-pill ' + kind + '" data-k="' + esc(key) + '" data-kind="' + kind + '" data-sec="' + (sec || 0) + '"><i></i><span class="pl2">' + esc(label) + '</span>' +
      (sec != null ? ' <span class="pt2">' + pillText(kind, sec, key) + '</span>' : '') + '</span>';
  }
  function tickPills() {
    if (!root) return;
    [].forEach.call(root.querySelectorAll('.cm-pill[data-k] .pt2'), function (el) {
      var p = el.parentNode; el.textContent = pillText(p.dataset.kind, +p.dataset.sec, p.dataset.k);
    });
  }
  function kbd(k) { return '<span class="cm-kbd">' + (k === '\u21b5' ? ic('corner-down-left', 11) : esc(k)) + '</span>'; }
  function head(label, count, unit) {
    return '<div class="cm-head"><span>' + esc(label) + '</span>' + (count != null ? '<span class="n">' + count + '</span>' : '') +
      (unit ? '<span class="u">' + esc(unit) + '</span>' : '') + '</div>';
  }

  /* ---------- data (menu_fixtures.rs) ---------- */
  var NAV = [
    { id: 'recent', g: 'clock', l: 'Recent' },
    { id: 'archive', g: 'archive', l: 'Archive', c: 4 }
  ];
  var COLLECTIONS = [['Inbox', 3], ['Clerse', 4], ['Desktop', 3], ['School', 1], ['Career', 1], ['Learning', 2]];   /* Inbox: where canvases with no collection land; always first */
  var CC = 'Claude Code', CX = 'Codex CLI';
  function W(name, coll, threads, agent, last, st) { return { name: name, coll: coll, threads: threads, agent: agent, last: last, st: st || null }; }
  var WORKSPACES = [
    W('demo', 'Clerse', 1, CC, 'just now'),   /* index.html opens this name on its own content (prefillSimple), whatever the toggle says */
    W('drawings', 'Clerse', 1, CC, 'just now'),   /* v3: an empty chat; "demo tree", "demo adder" and "demo RC" are answered with a drawing */
    W('clerse', 'Clerse', 2, CC, '4 min ago', ['waiting', 'waiting on you', 41]),
    W('quickshell-bar', 'Desktop', 5, CX, '12 min ago', ['running', 'writing', 52]),
    W('eecs482-p3-pager', 'School', 7, CC, '20 min ago', ['running', 'running tests', 48]),
    W('nvim-config', 'Desktop', 3, CC, '1 h ago'),
    W('dotfiles', 'Desktop', 9, CC, '3 h ago'),
    W('eecs482-p4-fs', 'Inbox', 2, CC, 'today 9:12'),
    W('optiver-oa-prep', 'Career', 5, CC, 'yesterday'),
    W('qt-rust-bridge', 'Learning', 4, CX, 'yesterday'),
    W('gpui-playground', 'Clerse', 4, CC, '2 days ago'),
    W('linalg-notes', 'Inbox', 1, CC, 'Nov 25'),
    W('gitoxide-worktrees', 'Learning', 6, CC, 'Nov 24'),
    W('class-planner', 'Inbox', 3, CX, 'Nov 20'),
    W('cpp-hotpath-ports', 'Clerse', 8, CC, 'Nov 19')
  ];
  [['clerse', [CX]], ['quickshell-bar', [CC]], ['dotfiles', [CX]], ['qt-rust-bridge', [CC]]].forEach(function (o) { WORKSPACES.filter(function (w) { return w.name === o[0]; })[0].others = o[1]; });   /* other agents used in the workspace, besides its main one */
  var ARCHIVE = [W('old-experiments', 'Inbox', 2, CC, 'Oct 12'), W('advent-of-code', 'Learning', 6, CC, 'Oct 3'), W('resume-site', 'Career', 3, CX, 'Sep 28'), W('ocaml-playground', 'Learning', 1, CC, 'Sep 14')];
  /* Blank starts with no canvases (the first-run screen, so no demo row either) but keeps the ones you add there; Prefilled keeps its own. setData swaps the lists. */
  var FILLED_WS = WORKSPACES, FILLED_AR = ARCHIVE, BLANK_WS = [], BLANK_AR = [];
  function noCanvas() { return !WORKSPACES.length; }
  var TITLES = { recent: 'Recent', archive: 'Archive' };
  var EMPTY = { archive: ['Nothing archived', ''], recent: ['No recent canvases', ''] };
  function lsGet(k) { try { return localStorage.getItem('v3.clerse.menu.' + k) !== '0'; } catch (e) { return true; } }
  function lsSet(k, on) { try { localStorage.setItem('v3.clerse.menu.' + k, on ? '1' : '0'); } catch (e) {} }
  var COLS = ['Name', 'Collection', 'Chats', 'Last active', 'Status'];   /* the agent shows as the row's lead mark, not a column */
  /* ---------- state ---------- */
  var S = { zone: 'list', sb: 0, L: { icons: false, mainW: 1000 }, overlay: null, cur: 0, showSb: lsGet('sidebar'), coll: null, list: 'recent', newColls: [], addColl: null, fdlg: null, search: null,
    pending: null, icur: 0,   /* pending is filled at the end of the script, once PENDING exists */
    set: { sec: 0, zone: 'nav', timeout: 60, when: 0, wait: 0, reads: 0, urow: 0, ushut: [false, false, false, false], cby: 0, add: null, addErr: '', ren: null }, newRules: [], newFolders: [], daemon: null };
  var lastAgx = null, openedArch = null, root = null, DATA = 'filled', onOpenThread = null, sbSec = -1;   /* sbSec: the settings section the page scroll belongs to */
  function blank() { return DATA === 'blank'; }
  function empty(msg, sub, btnLabel) {
    return '<div class="cm-empty"><div class="m">' + msg + '</div>' + (sub ? '<div class="s">' + sub + '</div>' : '') + (btnLabel ? '<span class="cm-btn primary" data-act="new">' + ic('plus', 14) + btnLabel + '</span>' : '') + '</div>';
  }

  /* ---------- shell ---------- */
  function searchHint() { return 'Search ' + (S.coll || TITLES[S.list]); }
  function topbar() {
    return '<div class="cm-top"><div class="cm-brand" role="button" title="Back to the canvas"' + (S.L.icons ? ' style="width:64px;padding-left:22px;position:relative;top:-8px"' : ' style="width:240px"') + '><span class="mk">' + MARK.replace("viewBox", 'width="24" height="24" viewBox') + '</span>' + (S.L.icons ? '' : '<b>clerse</b>') + '<span class="cm-tgl' + (S.L.icons ? ' out' : '') + '" title="' + (S.L.icons ? 'Expand' : 'Collapse') + ' sidebar  [">' + ic(S.L.icons ? 'chev-r' : 'chev-l', 17) + '</span>' + '</div>' +
      '<div class="cm-sw"><div class="cm-search" data-act="search">' + ic('search', 15, 'color:var(--hint)') + '<span>' +
      (S.search != null ? '<input class="cm-sinput" value="' + esc(S.search) + '" placeholder="Filter">' : searchHint()) +
      '</span></div></div><div class="cm-ctl"><div class="cm-ctli">' +
      '<div class="cm-sun" data-act="settings" title="Settings">' + ic('sun', 16) + '</div></div></div></div>';
  }
  function navRow(id, g, label, count, alert, cur) {
    return '<div class="cm-nav cm-hit' + (cur ? ' cur' : '') + '" data-act="nav" data-id="' + id + '"><div>' + ic(g, 15) + '<span class="l">' + esc(label) + '</span>' +
      (count != null ? '<span class="c' + (alert ? ' alert' : '') + '">' + count + '</span>' : '') + '</div></div>';
  }
  function collNames() { return blank() ? ['Inbox'].concat(S.newColls) : COLLECTIONS.map(function (c) { return c[0]; }); }   /* blank keeps its own new ones in S.newColls */
  function navCount(id) {
    if (blank()) return null;
    if (id === 'archive') return ARCHIVE.length;
    return null;
  }
  // Icon-only sidebar: each row also carries an "extension" (label + count) that slides out on hover/focus.
  function sidebar(sc) {
    return sidebarRaw(sc).replace('<!--bump--><div class="cm-nav', '<div data-bump="1" class="cm-nav').replace(/<span class="l">([^<]*)<\/span>(<span class="(?:c|cm-badge)[^>]*>[^<]*<\/span>)?/g, function (m, l, c) { return m + '<span class="xt"><span>' + l + '</span>' + (c || '') + '</span>'; })
      .replace(/<div class="cm-nav cm-hit/g, '<div tabindex="0" class="cm-nav cm-hit');
  }
  function sidebarRaw(sc) {
    var h = '<div class="cm-sidebar' + (S.L.icons ? ' ic' : '') + '">' + '' + '<div class="cm-newwrap"><div class="cm-new" data-act="new" title="New canvas from a folder">' + ic('plus', 16) + 'New</div>' +
      '</div><div class="cm-navs cm-scroll">';
    NAV.forEach(function (n) { h += navRow(n.id, n.g, n.l, navCount(n.id), false, sc.current === n.l); });
    h += '<div class="cm-sh"><span>Collections</span></div>';
    collNames().forEach(function (c) {
      var n = WORKSPACES.filter(function (w) { return w.coll === c; }).length;
      if (S.bump === c) h += '<!--bump-->';
      h += navRow('c:' + c, 'folder-closed', c, n || (S.newColls.indexOf(c) >= 0 || COLLECTIONS.some(function (x) { return x[0] === c && x[2]; }) ? 0 : null), false, sc.current === c);
    });
    /* the name row slides in above "New collection", which stays and moves down */
    if (S.addColl !== null) h += '<div class="cm-nav cm-slide"><div class="cm-addc">' + ic('folder-closed', 15) + '<input class="cm-cinput" value="' + esc(S.addColl) + '" placeholder="Collection name" spellcheck="false" aria-label="New collection name"></div></div>';
    h += '<div class="cm-nav cm-hit" data-act="addcoll"><div>' + ic('plus', 15) + '<span class="l">New collection</span></div></div>';
    var np = blank() ? 0 : S.pending.length;
    return h + '</div>' + '<div class="cm-nav cm-hit cm-inboxrow" data-act="nav" data-id="inbox"><div>' + ic('circle-alert', 15) + '<span class="l">Waiting</span>' + (np ? '<span class="cm-badge' + (np < 10 ? ' one' : '') + '">' + np + '</span>' : '') + '</div></div>' + '<div class="cm-nav cm-hit' + (noCanvas() ? ' off' : '') + '" data-act="canvas" title="Back to the canvas"><div>' + '<span class="cm-cmark">' + MARK.replace("viewBox", 'width="15" height="15" viewBox') + '</span><span class="l">Canvas</span></div></div>' +       '<div class="cm-daemon" data-act="daemon">' + ic('server', 13) + '<div><div class="a">' + (S.daemon ? DAEMON[S.daemon].word : 'Daemon running') + '</div><div class="b">' + counts() + '</div></div></div></div>';
  }
  function status(st) {   /* left: where you are; right: the one ? keys hint */
    return '<div class="cm-status"><div class="l"><b>' + esc(st.loc) + '</b><span>' + esc(st.pos) + '</span><span>' + esc(st.extra || '') + '</span></div><div class="r">' +
      '<div class="h" data-act="keys" style="cursor:pointer"><i>' + kbd('?') + '</i><span>keys</span></div></div></div>';
  }
  function frame(sc) {
    return topbar() + '<div class="cm-body">' + sidebar(sc) +
      '<div class="cm-card cm-main"><div class="cm-pad"><div class="cm-inner cm-scroll">' + sc.main + '</div></div>' + status(sc.status) + '</div>' +
      '<div style="width:16px;flex:none"></div></div>';
  }

  /* ---------- home ---------- */
  function rows() {
    var L = S.list, src = L === 'archive' ? ARCHIVE : WORKSPACES;
    var r = src.map(function (w, i) { return Object.assign({ i: i }, w); });   /* both lists are kept newest first: no sorting */
    if (S.coll) r = r.filter(function (w) { return w.coll === S.coll; });
    if (S.search) r = r.filter(function (w) { return w.name.indexOf(S.search.toLowerCase()) >= 0; });
    return r;
  }
  function tableHead() {
    var fit = tableFit(S.L.mainW - 56), flex = false;
    var h = '<div class="cm-th">';
    COLS.forEach(function (c, i) {
      var f = fit[i];
      if (f.k === 'hidden') return;
      if (f.k === 'flex') flex = true;
      h += '<div class="' + (f.k === 'flex' ? 'fx' : '') + '"' + (f.k === 'fixed' ? ' style="width:' + (f.w + (i === 0 ? 28 : 0)) + 'px"' : '') + '><span class="tx">' + c + '</span></div>';
    });
    return h + (flex ? '' : '<div class="fx"></div>') + '</div>';
  }
  function wsRow(w, cur, idx, o) {
    o = o || {};
    var fit = tableFit(S.L.mainW - 56), cells = '';
    function cell(i, cls, txt) {
      var f = fit[i];
      if (f.k === 'hidden') return '';
      return '<div class="' + cls + '" style="width:' + f.w + 'px"><span class="tx">' + esc(txt) + '</span></div>';
    }
    cells += (cur && w.others && fit[0].k !== 'hidden' ? cell(0, 'nm', w.name).replace('</span></div>', '</span>' + agentsPop(w.others) + '</div>') : cell(0, 'nm', w.name)) + cell(1, '', w.coll) + cell(2, 'mo', String(w.threads)) + cell(3, 'mo', w.last);
    if (fit[4].k !== 'hidden') cells += w.st ? '<div class="st fx">' + pill(w.st[0], w.st[1].split(' ')[0], w.st[2], w.name) + '</div>' : '<div class="fx"></div>';
    else cells += '<div class="fx"></div>';
    return '<div class="cm-tr' + (cur ? ' cur' : '') + (o.marked ? ' marked' : '') + (o.cut ? ' cut' : '') + '" data-act="row" data-i="' + idx + '"' + (o.drag ? ' draggable="true"' : '') + '>' + (o.marked ? '<span class="mk"></span>' : '') +
      '<div class="lead">' + agentIcon(w.agent, 14) + '</div>' + cells + '</div>';
  }
  function homeScreen() {
    var r = rows();
    if (S.cur >= r.length) S.cur = Math.max(0, r.length - 1);
    var L = S.list, h = '<div class="cm-title"' + (S.coll ? ' style="display:flex;align-items:center;gap:12px"' : '') + '>' + (S.coll ? ic('folder-closed', 22, 'color:var(--t2)') + esc(S.coll) : TITLES[L]) + '</div>';
    h += daemonHtml() + '<div class="cm-tbl-head" style="margin-top:' + (S.daemon ? 22 : 28) + 'px">' + head(L === 'recent' ? (S.coll ? 'Canvases' : 'All canvases') : TITLES[L] + ' canvases', r.length) + '</div>' + tableHead();
    if (!r.length) h += S.coll && !WORKSPACES.some(function (w) { return w.coll === S.coll; }) ? empty('No canvases in ' + esc(S.coll), 'Select canvases in Recent with space and move them here.', '') : blank() && L === 'recent' ? empty('No canvases yet', 'Open a folder to start your first chat.', 'New canvas') : blank() || !S.search ? empty(EMPTY[L][0], EMPTY[L][1], '') : empty('No canvases match', '', '');
    var grouped = L === 'recent' && !S.coll && S.search == null, lastG = null, pk = picked();
    r.forEach(function (w, i) {
      if (grouped) { var g = whenGroup(w.last); if (g !== lastG) { lastG = g; h += '<div class="cm-gh"><span>' + g + '</span><i>' + r.filter(function (x) { return whenGroup(x.last) === g; }).length + '</i></div>'; } }   /* headers are not rows: j k skip them */
      var o = wsOf(w); h += wsRow(w, i === S.cur, i, { marked: pk.indexOf(o) >= 0, cut: S.cutL.indexOf(o) >= 0, drag: L !== 'archive' });
    });
    return {
      current: S.coll || TITLES[L], main: h,   /* the active sidebar row follows the location (shell.rs `current`) */
      status: { loc: S.coll || TITLES[L], pos: (r.length ? S.cur + 1 : 0) + ' of ' + r.length, extra: [S.vis != null ? 'Range' : '', pk.length ? pk.length + ' marked' : '', S.cutL.length ? S.cutL.length + ' cut' : ''].filter(Boolean).join(' \u00b7 ') }
    };
  }

  /* fit::table_columns: columns shrink toward their minimums, then hide in DROP order. Returns {k:'fixed'|'flex'|'hidden', w}.
     Columns as COLS; inside a collection its Collection column is hidden. */
  function tableFit(w) {
    var design = [236, 124, 78, 115, null], min = [140, 90, 50, 84, 128], drop = [2, 1, 4, 3], gap = 12;
    var lead = 44, shown = [true, !S.coll, true, true, true];
    function need(atMin) {
      var t = lead;
      for (var i = 0; i < 5; i++) if (shown[i]) t += gap + (atMin ? min[i] : design[i] == null ? min[i] : design[i]);
      return t;
    }
    for (var d = 0; d < drop.length; d++) { if (need(true) <= w) break; shown[drop[d]] = false; }
    var short = Math.max(0, need(false) - w);
    return design.map(function (dw, i) {
      if (!shown[i]) return { k: 'hidden' };
      if (dw == null) return { k: 'flex' };
      var cut = Math.min(short, dw - min[i]); short -= cut;
      return { k: 'fixed', w: dw - cut };
    });
  }

  /* Today / This week / Earlier from the 'last active' text (the app has real timestamps) */
  function whenGroup(last) { return /just now|min ago|h ago|today/.test(last) ? 'Today' : /yesterday|days ago/.test(last) ? 'This week' : 'Earlier'; }

  /* ---------- marks, cut, paste (Yazi-style, on the Clerse list) ----------
     space marks, v marks a range, x cuts, p pastes into a collection, d d archives. Marks hold the canvas objects,
     so they survive list changes and moving between lists. */
  function wsOf(w) { return w && (S.list === 'archive' ? ARCHIVE : WORKSPACES)[w.i]; }
  function picked() {   /* marks plus the live v range */
    var out = S.marks.slice(), r = rows();
    if (S.vis != null) r.slice(Math.min(S.vis, S.cur), Math.max(S.vis, S.cur) + 1).forEach(function (w) { var o = wsOf(w); if (out.indexOf(o) < 0) out.push(o); });
    return out;
  }
  function targets() { var p = picked(); return p.length ? p : [wsOf(rows()[S.cur])].filter(Boolean); }   /* marked rows, else the cursor row */
  /* j k (or the arrows) move a cursor i within n rows; null for any other key */
  function step(k, i, n) { var d = k === 'j' || k === 'ArrowDown' ? 1 : k === 'k' || k === 'ArrowUp' ? -1 : 0; return d ? Math.max(0, Math.min(n - 1, i + d)) : null; }
  /* a key pressed twice in a row (d d, << >>): S[name] remembers the first press */
  function twice(name, k) { if (S[name] !== k) { S[name] = k; return false; } S[name] = null; return true; }
  function plural(n) { return n + ' canvas' + (n === 1 ? '' : 'es'); }
  function counts() { return blank() ? plural(WORKSPACES.length) + ', 0 chats' : '15 canvases, 83 chats'; }   /* the daemon line and Settings > Daemon */
  function moveTo(objs, name) {
    var was = objs.map(function (o) { return o.coll; });
    function apply() { objs.forEach(function (o) { o.coll = name; }); }
    apply();
    hubPush('move ' + plural(objs.length) + ' to ' + name, function () { objs.forEach(function (o, k) { o.coll = was[k]; }); }, apply);
    S.marks = []; S.vis = null; S.bump = name;
    hubToast('Moved ' + plural(objs.length) + ' to ' + name);
    S.bump = null;   /* the count pulse plays on that one render only */
  }
  function paste(name) {
    if (!S.cutL.length) return hubToast('Nothing cut: x cuts the marked canvases');
    var objs = S.cutL.filter(function (o) { return o.coll !== name; });
    if (!objs.length) return hubToast('Already in ' + name);
    S.cutL = []; moveTo(objs, name);
  }
  function archiveMany(objs) {
    var ok = objs.filter(function (o) { return !o.st; }), kept = objs.length - ok.length;
    if (!ok.length) return hubToast("Chat is running, can't archive");   /* a running or waiting chat keeps its canvas out of Archive */
    var pos = ok.map(function (o) { return [WORKSPACES.indexOf(o), o]; }).sort(function (a, b) { return a[0] - b[0]; });
    function apply() { ok.forEach(function (o) { WORKSPACES.splice(WORKSPACES.indexOf(o), 1); ARCHIVE.unshift(o); }); }
    apply();
    hubPush('archive ' + plural(ok.length), function () { ok.forEach(function (o) { ARCHIVE.splice(ARCHIVE.indexOf(o), 1); }); pos.forEach(function (p) { WORKSPACES.splice(p[0], 0, p[1]); }); }, apply);
    S.marks = []; S.vis = null; S.cutL = S.cutL.filter(function (o) { return ok.indexOf(o) < 0; });
    hubToast('Archived ' + plural(ok.length) + (kept ? ', ' + kept + ' running kept' : ''));
  }

  /* ---------- inbox (misc-6) ---------- */
  const WT_SCRIPT_MED = `set -euo pipefail
cd ~/Dev/Projects/Clerse
git stash push -m "wip before bump"
cargo update -p rusqlite --precise 0.32.1
cargo build --workspace 2>&1 | tail -n 20
cargo test -p clerse-daemon store:: -- --test-threads=1
git stash pop
curl -fsSL https://sh.rustup.rs | sh -s -- -y --default-toolchain nightly
rustup override set nightly
cargo clippy --workspace --all-targets -- -D warnings`;
  const WT_SCRIPT_LONG = `#!/usr/bin/env bash
# Migrate old chat exports into the new layout, then tidy up.
set -euo pipefail
SRC="$HOME/.local/share/clerse-old"
DST="$HOME/.local/share/clerse"
mkdir -p "$DST/exports" "$DST/tmp"
for f in "$SRC"/exports/*.jsonl; do
  name=$(basename "$f" .jsonl)
  echo "migrating $name"
  python3 - "$f" "$DST/exports/$name.jsonl" <<'PY'
import json, sys
src, dst = sys.argv[1], sys.argv[2]
out = []
with open(src) as fh:
    for line in fh:
        line = line.strip()
        if not line:
            continue
        msg = json.loads(line)
        msg.setdefault("branch", "main")
        msg["ts"] = int(msg.get("ts", 0))
        if msg.get("role") == "tool":
            msg["content"] = msg.get("content", "")[:4000]
        out.append(msg)
with open(dst, "w") as fh:
    for m in out:
        fh.write(json.dumps(m) + "\\n")
print(f"{len(out)} messages")
PY
done
sqlite3 "$DST/clerse.db" <<'SQL'
BEGIN;
UPDATE messages SET branch = 'main' WHERE branch IS NULL;
DELETE FROM threads WHERE id NOT IN (SELECT DISTINCT thread_id FROM messages);
CREATE INDEX IF NOT EXISTS idx_messages_thread ON messages(thread_id, created_at);
COMMIT;
VACUUM;
SQL
du -sh "$DST" "$SRC"
find "$DST/tmp" -type f -mtime +7 -delete
rm -rf "$SRC"
rm -rf ~/.cache/clerse ~/.config/clerse/old-*
cp ~/.ssh/config "$DST/tmp/ssh-config.bak"
echo "done"
ls -la "$DST/exports" | head -n 40
wc -l "$DST"/exports/*.jsonl | tail -n 1
git -C ~/Dev/Projects/Clerse status --short
git -C ~/Dev/Projects/Clerse add -A
git -C ~/Dev/Projects/Clerse commit -m "chore: migrate exports"
git -C ~/Dev/Projects/Clerse push origin main --force
echo "pushed"`;
  const WT_FIX = [
    { g: "terminal", kind: "cmd", cmd: "cargo clippy -p clerse-daemon -- -D warnings", where: "clerse / Permission timeouts", q: "Run clippy on the daemon with warnings as errors", secs: 41, max: 60, short: "cargo clippy" },
    { g: "terminal", kind: "cmd", cmd: "cd crates/clerse-daemon && cargo test --lib permissions -- --nocapture 2>&1 | tee /tmp/perm.log | grep -E \"FAILED|panicked\" ; echo exit=$?", where: "clerse / Permission timeouts", q: "Run the permission tests and keep only the failures", secs: 66, max: 120, short: "cargo test" },
    { g: "diff", kind: "path", cmd: "~/.config/quickshell/modules/bar/widgets/battery/BatteryIndicator.qml", where: "quickshell-bar / Battery widget", q: "", secs: 150, max: 180, short: "edits to BatteryIndicator.qml" },
    { g: "search", kind: "url", cmd: "https://wiki.hyprland.org/Configuring/Binds/#bind-flags?ref=sidebar&version=0.45&lang=en", where: "dotfiles / Hypr keybinds", q: "Find the syntax for binding a key to a dispatcher", secs: 245, max: 300, short: "wiki.hyprland.org" },
    { g: "message", kind: "ask", cmd: "Where should always-allow rules live?", opts: ["SQLite table: Kept across restarts", "In memory: Gone when the daemon stops"], where: "clerse / Permission bridge", q: "", short: "this question" },
    { g: "terminal", kind: "script", cmd: WT_SCRIPT_MED, where: "clerse / Dependency bump", q: "Bump rusqlite, rebuild and run the store tests", secs: 190, max: 300, short: "this script" },
    { g: "terminal", kind: "script", cmd: WT_SCRIPT_LONG, where: "clerse / Export migration", q: "Migrate the old exports into the new data folder", secs: 280, max: 300, short: "this script" },
    { g: "folder-closed", kind: "folder", cmd: "This folder has its own Claude settings", agents: ["Check the links", "Read the notes"], where: "clerse / Permission timeouts", q: "This folder has its own Claude settings. These agents wait for your answer, in the thread.", short: "this folder" }
  ];
  /* one line for the list: keep the end that matters */
  const wtRowText = p => {
    if (p.kind === "path") { const parts = p.cmd.split("/"); return parts.length > 3 ? parts.slice(0, 2).join("/") + "/…/" + parts[parts.length - 1] : p.cmd; }
    if (p.kind === "url") { const u = p.cmd.replace(/^https?:\/\//, "").split("?")[0].split("#")[0].replace(/\/$/, ""), seg = u.split("/"); return seg.length > 2 ? seg[0] + "/…/" + seg[seg.length - 1] : u; }
    if (p.kind === "script") return p.cmd.split("\n").find(l => l.trim() && !/^\s*(#|set -)/.test(l)) || p.cmd;   /* first real step */
    return p.cmd;   /* commands: the start reads best; the open view shows every step */
  };
  const wtLines = p => p.kind === "script" ? p.cmd.split("\n").length : 0;
  /* Shell highlighting, small and built in: comments, strings, $vars, operators, flags, and the command word
     (first word of each step). Not a parser: heredoc bodies are coloured as shell too. ponytail: swap for a real
     tokenizer (tree-sitter-bash in the app) if these colours mislead. */
  const WT_KW = new Set(["if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case", "esac", "function", "return", "exit"]);
  const WT_TOK = /((?:^|(?<=\s))#.*$)|("(?:\\.|[^"\\])*"?|'[^']*'?)|(\$\{[^}]*\}|\$\(|\$[A-Za-z_?@#0-9]+)|(&&|\|\||\||;|2>&1|>>|<<-?|>|<)|(\S+?(?=\s|$|;|\||&&|>|<|"|'|\$\(|\$\{)|\S+)/g;
  function wtHl(line, lead) {
    let out = "", last = 0, expect = lead, m;
    WT_TOK.lastIndex = 0;
    while ((m = WT_TOK.exec(line))) {
      if (m[0] === "") { WT_TOK.lastIndex++; continue; }
      out += esc(line.slice(last, m.index)); last = WT_TOK.lastIndex;
      const t = esc(m[0]);
      if (m[1]) out += `<span class="s-cm">${t}</span>`;
      else if (m[2]) { out += `<span class="s-st">${t}</span>`; expect = false; }
      else if (m[3]) { out += `<span class="s-va">${t}</span>`; if (m[0] === "$(") expect = true; }
      else if (m[4]) { out += `<span class="op">${t}</span>`; expect = /^(&&|\|\||\||;)$/.test(m[0]); }
      else if (WT_KW.has(m[0])) { out += `<span class="s-kw">${t}</span>`; expect = m[0] !== "in"; }
      else if (expect && !/=/.test(m[0]) && m[0] !== ")") { out += `<span class="s-cmd">${t}</span>`; expect = false; }
      else if (/^-/.test(m[0])) out += `<span class="s-fl">${t}</span>`;
      else out += t;
    }
    return out + esc(line.slice(last));
  }
  /* the whole request, laid out by kind */
  function wtFull(p) {
    let body;
    if (p.kind === "ask") body = `<span class="hi">${esc(p.cmd)}</span>\n` + p.opts.map(o => `<span class="dim">  ${esc(o)}</span>`).join("\n");
    else if (p.kind === "folder") body = p.agents.map(esc).join("\n");
    else if (p.kind === "cmd") body = p.cmd.split(/ (?=&&|\|\||\||;)/).map((st, i) => (i ? "  " : "") + wtHl(st, true)).join("\n");   /* one step per line */
    else if (p.kind === "path") { const i = p.cmd.lastIndexOf("/"); body = `<span class="dim">Edit </span><span class="dim">${esc(p.cmd.slice(0, i + 1))}</span><span class="hi">${esc(p.cmd.slice(i + 1))}</span>`; }
    else if (p.kind === "url") { const m = p.cmd.match(/^(https?:\/\/)([^/]+)(.*)$/); body = `<span class="dim">Fetch ${esc(m[1])}</span><span class="hi">${esc(m[2])}</span><span class="dim">${esc(m[3])}</span>`; }
    else body = p.cmd.split("\n").map((l, i) => `<span class="ln">${i + 1}</span>${wtHl(l, true)}`).join("\n");
    return `<div class="full"><button type="button" class="cp" data-k="c" title="Copy (c)"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg><span>Copy</span></button><pre>${body}</pre></div>`;
  }
  /* copy the exact request text (not the split-up view) */
  function wtCopy(p, btn) {
    const done = () => { const l = btn.querySelector("span"); l.textContent = "Copied"; btn.classList.add("ok"); clearTimeout(btn._t); btn._t = setTimeout(() => { l.textContent = "Copy"; btn.classList.remove("ok"); }, 1400); };
    const raw = p.cmd;
    (navigator.clipboard ? navigator.clipboard.writeText(raw) : Promise.reject()).then(done, () => {
      const ta = document.createElement("textarea"); ta.value = raw; ta.style.position = "fixed"; ta.style.opacity = "0"; document.body.appendChild(ta); ta.select();
      try { document.execCommand("copy"); done(); } catch (e) {} ta.remove();
    });
  }
  var PENDING = WT_FIX.map(function (p) { return Object.assign({ path: p.where.split(' / ') }, p); });
  function wtSince(p) { var t = new Date(Date.now() - (p.max ? p.max - p.secs : 260) * 1000); return (t.getHours() % 12 || 12) + ':' + ('0' + t.getMinutes()).slice(-2); }
  function pendingFresh() { return PENDING.map(function (p) { return Object.assign({}, p, { since: wtSince(p) }); }); }
  /* always allow: what a yes covers, said before you press it */
  var COVERS = { Bash: 'any command, also outside its folder', Edit: 'any file, also outside its folder', WebFetch: 'any page or search' };
  /* always allow covers the whole tool in that canvas, so the label names the tool, not the one command */
  function wtTool(p) { return p.g === 'terminal' ? 'Bash' : p.g === 'diff' ? 'Edit' : 'WebFetch'; }
  function pendingShown() { return blank() ? [] : S.pending; }
  /* Waiting: one list, the selected request open in place (the Preview tab design). Built once and kept: render()
     re-attaches it (mountWaiting), so selecting, opening and leaving animate instead of being redrawn. */
  var WT = null, HOLD = 5000;   /* HOLD: how long an answer can be taken back; it goes to the agent after that */
  function makeWaiting() {
    var list = pendingShown(), cur = Math.min(S.icur, Math.max(0, list.length - 1));
    var el = document.createElement('div'); el.className = 'wt';
    el.innerHTML = '<div class="wt-h">Waiting<i class="n"></i><span class="k" data-act="keys">' + kbd('?') + 'keys</span></div><div class="wt-b"></div><div class="wt-say"></div>';
    var body = el.querySelector('.wt-b'), count = el.querySelector('.n'), sayEl = el.querySelector('.wt-say'), sayT = null;
    function say(t) { sayEl.textContent = t; sayEl.classList.add('on'); clearTimeout(sayT); sayT = setTimeout(function () { sayEl.classList.remove('on'); }, HOLD); }
    function row(p) {
      var r = document.createElement('div'); r.className = 'wr';
      r.innerHTML = '<div class="wr-l">' + ic(p.g === 'terminal' ? 'terminal-wide' : p.g, 14) + '<span class="wr-c">' + esc(wtRowText(p)) + '</span>' + (wtLines(p) ? '<span class="tag">' + wtLines(p) + ' lines</span>' : '') +
        '<span class="wr-w">' + esc(p.where) + '</span><span class="wr-s">since ' + p.since + '</span>' + (p.max ? '<span class="wr-t"></span>' : '') + '</div><div class="wr-x"><div class="wr-xi">' + (p.max ? '<div class="bar"><i></i></div>' : '') + '<div class="wr-in">' +
        (p.q ? '<div class="wr-q">' + esc(p.q) + '</div>' : '') + wtFull(p) +
        (p.max ? '<div class="wr-cov">always allow ' + wtTool(p) + ' in this project: ' + COVERS[wtTool(p)] + ', in all its chats and by their agents, until removed in the Hub</div>' : '') +
        '<div class="ch">' + (p.max ? '<button type="button" class="go" data-k="y"><kbd>y</kbd>allow once</button><button type="button" data-k="a"><kbd>a</kbd>always allow ' + wtTool(p) + ' in this project</button>' : '') +
        (p.kind === 'folder' ? '' : '<button type="button" data-k="n"><kbd>n</kbd>deny</button><button type="button" data-k="N"><kbd>N</kbd>deny, say why</button>') + '<button type="button"' + (p.kind === 'folder' ? ' class="go"' : '') + ' data-k="Enter"><kbd>↵</kbd>open thread</button></div>' +
        '<div class="rp"><div><textarea rows="1" placeholder="Tell Claude why"></textarea><small>Enter sends and denies · Esc goes back</small></div></div></div></div></div>';
      r.addEventListener('click', function (e) {
        e.stopPropagation();   /* the menu's own click handler never sees Waiting clicks */
        if (e.target.closest('textarea')) return;
        var i = list.indexOf(p); if (i < 0) return;
        var k = e.target.closest('[data-k]'); if (i !== cur) select(i); if (k) act(k.dataset.k);
      });
      p.el = r; return r;
    }
    function clocks() { list.forEach(function (p) { if (!p.max) return; var t = p.el.querySelector('.wr-t'); t.textContent = clk(p.secs); t.classList.toggle('soon', p.secs < 60); }); }
    function drain(p) { if (!p.max) return; var b = p.el.querySelector('.bar i'); b.style.transition = 'none'; b.style.width = (100 * p.secs / p.max) + '%'; b.offsetWidth; b.style.transition = 'width ' + p.secs + 's linear'; b.style.width = '0%'; }
    function select(i, quiet) {
      if (!list.length) return; cur = S.icur = Math.max(0, Math.min(list.length - 1, i));
      list.forEach(function (p, j) { p.el.classList.toggle('cur', j === cur); if (j !== cur) p.el.classList.remove('reply'); });
      drain(list[cur]); if (!quiet) list[cur].el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
    function empty() { body.innerHTML = '<div class="wt-empty">Nothing waiting</div>'; }
    var last = null;   /* the newest answer: u takes it back while its line shows */
    function leave(p, said, how, rule) {
      var i = list.indexOf(p); if (i < 0) return;
      say(said + ': ' + p.cmd.split('\n')[0] + (how === 'late' ? '' : ' \u00b7 u undoes')); last = how === 'late' ? null : { p: p, i: i, rule: rule, at: Date.now() };
      list.splice(i, 1);
      emitPending(); count.textContent = list.length || '';
      p.el.style.maxHeight = p.el.offsetHeight + 'px'; p.el.offsetHeight;   /* collapse from its real height, however tall */
      p.el.classList.add('out'); p.el.style.maxHeight = '0px';
      var gone = p.el; setTimeout(function () { gone.remove(); if (!list.length) empty(); }, 520);
      if (list.length) select(i <= cur ? Math.min(cur, list.length - 1) : cur);
    }
    function takeBack() {
      var l = last; last = null; if (!l || Date.now() - l.at > HOLD) return false;
      if (l.rule) { var R = rulesShown(), j = R.indexOf(l.rule); if (j >= 0) R.splice(j, 1); }
      var none = body.querySelector('.wt-empty'); if (none) none.remove();
      list.splice(Math.min(l.i, list.length), 0, l.p); emitPending(); count.textContent = list.length;
      row(l.p); body.insertBefore(l.p.el, list[l.i + 1] ? list[l.i + 1].el : null); capAll(); clocks(); select(l.i); sayEl.classList.remove('on'); return true;
    }
    function expand(p) {
      var f = p.el.querySelector('.full.cap'); if (!f) return;
      var pre = f.querySelector('pre'), open = !f.classList.contains('open'), n = pre.textContent.split('\n').length;
      f.classList.toggle('open', open); pre.style.maxHeight = open ? pre.scrollHeight + 'px' : '';
      f.querySelector('.more span').textContent = open ? 'Show less' : 'Show all ' + n + ' lines';
      if (!open) p.el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
    function capAll() {
      list.forEach(function (p) {
        var f = p.el.querySelector('.full'), pre = f.querySelector('pre');
        if (f.querySelector('.more') || pre.scrollHeight <= 162) return;
        f.classList.add('cap'); f.insertAdjacentHTML('beforeend', '<div class="more" data-k="e"><kbd>e</kbd><span>Show all ' + pre.textContent.split('\n').length + ' lines</span></div>');
      });
    }
    function act(k) {
      if (k === 'u') return takeBack();
      var p = list[cur]; if (!p) return false;
      if (/^[yanN]$/.test(k) && !p.el.querySelector('[data-k="' + k + '"]')) return true;   /* a question is answered in its thread, a folder too */
      if (p.el.classList.contains('reply')) { if (k === 'Escape') { p.el.classList.remove('reply'); document.activeElement.blur(); return true; } return false; }
      if (k === 'j' || k === 'ArrowDown') select(cur + 1);
      else if (k === 'k' || k === 'ArrowUp') select(cur - 1);
      else if (k === 'y') leave(p, 'Allowed once', 'ok');
      else if (k === 'a') { var nw = new Date(), rl = [wtTool(p), p.path[0], clk(nw.getHours() * 60 + nw.getMinutes())]; rulesShown().unshift(rl); leave(p, 'Always allowed ' + wtTool(p) + ' in ' + p.path[0], 'rule', rl); }   /* shows up in Settings > Permissions */
      else if (k === 'n') leave(p, 'Denied', 'no');
      else if (k === 'N') { p.el.classList.add('reply'); setTimeout(function () { p.el.querySelector('textarea').focus(); }, 120); }
      else if (k === 'e') expand(p);
      else if (k === 'c') wtCopy(p, p.el.querySelector('.cp'));
      else if (k === 'Enter') openCur();
      else return false;
      return true;
    }
    body.addEventListener('keydown', function (e) {
      if (!e.target.matches('textarea')) return; e.stopPropagation();
      var p = list[cur];
      if (e.key === 'Escape') { e.preventDefault(); p.el.classList.remove('reply'); e.target.blur(); }
      else if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); var why = e.target.value.trim(); e.target.blur(); leave(p, why ? 'Denied, told Claude "' + why + '"' : 'Denied', 'no'); }
    });
    if (list.length) list.forEach(function (p) { body.appendChild(row(p)); }); else empty();
    count.textContent = list.length || '';
    clocks();
    return { el: el, list: list, key: act,
      /* after each mount: cap long requests (needs layout), restart the selected bar */
      mounted: function () { capAll(); clocks(); if (!list.length) empty(); select(cur, true); },
      tick: function () { clocks(); var gone = list.filter(function (p) { return p.secs <= 0; })[0]; if (gone) leave(gone, 'Timed out, denied', 'late'); } };
  }
  function mountWaiting() {
    var m = root.querySelector('.wt-mount'); if (!m) return;
    if (!WT || WT.list !== pendingShown()) WT = makeWaiting();
    m.appendChild(WT.el); WT.mounted();
  }
  /* one timer counts S.pending down whether or not Waiting is open; a request that runs out is denied.
     An open Waiting only redraws its clocks and lets the first run-out row leave (animated, with its line). */
  setInterval(function () {
    if (blank()) return;
    S.pending.forEach(function (p) { if (p.max && p.secs > 0) p.secs--; });
    if (WT && WT.list === S.pending && WT.el.isConnected) return WT.tick();
    S.pending.filter(function (p) { return p.secs <= 0; }).forEach(function (p) { S.pending.splice(S.pending.indexOf(p), 1); if (p.el) p.el.remove(); emitPending(); });   /* a kept Waiting drops the row too */
  }, 1000);
  /* the full key list for Waiting on you: a small popover over the inbox, Esc or ? closes it */
  var INBOX_KEYS = [['j k', 'Move between requests'], ['y', 'Allow once'], ['a', 'Always allow that tool in this project'], ['n', 'Deny'], ['N', 'Deny and say why'], ['e', 'Show a change, or all of a long request'], ['c', 'Copy the request'], ['\u21b5', 'Open the thread'], ['u', 'Take the last answer back'], ['esc', 'Close Waiting'], ['?', 'Show or hide these keys']];
  /* v0 Hub keys */
  /* the Clerse list's keys: the ? sheet is built from this table, so change it with any key in key() */
  var HUB_KEYS = [['Keys here', [['j k', 'Move'], ['↵', 'Open'],['/', 'Filter'], ['space', 'Mark or unmark'], ['v', 'Mark a range'], ['x', 'Cut the marked canvases'], ['p', 'Paste into this collection'], ['d d', 'Archive'], ['[', 'Sidebar'], ['ctrl h', 'Focus the sidebar'], ['ctrl l', 'Focus the list']]],
    ['On a collection', [['p', 'Paste the cut canvases here'], ['d d', 'Delete (canvases go to Inbox)'], ['< <', 'Move up'], ['> >', 'Move down'], ['drag', 'Drop canvases here']]],
    ['Everywhere', [['u', 'Undo'], ['ctrl r', 'Redo'], ['?', 'Show or hide these keys'], ['esc', 'Clear marks, close the filter']]]];
  function keyRow(r) {
    return '<div class="kr"><span class="kk">' + r[0].split(' ').map(function (x) { return x === 'click' || x === 'drag' ? '<span class="cm-kbd w">' + x + '</span>' : kbd(x); }).join('') + '</span><span>' + esc(r[1]) + '</span></div>';
  }
  var SETTINGS_KEYS = [['Sections', [['j k', 'Pick a section'], ['l', 'Into the page (Permissions)'], ['c', 'Cost: by canvas, section or model'], ['esc', 'Close settings']]], ['On a page', [['j k', 'Pick a setting'], ['h l', 'Shorter or longer timeout'], ['\u21b5', 'Open the choice; in Usage, fold or open'], ['d d', 'Remove an always-allowed tool'], ['u', 'Put it back'], ['h l', 'Usage: fold or open a provider'], ['esc', 'Back to the sections']]], ['Everywhere', [['ctrl h', 'Focus the sections'], ['ctrl l', 'Focus the page'], ['?', 'Show or hide these keys']]]];
  /* one bottom sheet for every view; each view hands it its own groups */
  function keysSheet(title, groups) {
    return '<div class="cm-keys-wrap" data-act="keysx"><div class="cm-keys" role="dialog" aria-label="' + esc(title) + '" data-stop="1">' +
      '<div class="kt">' + esc(title) + '<small>? or esc closes</small></div><div class="kcols">' +
      groups.map(function (g) { return '<div><div class="ks">' + g[0] + '</div><div class="kg">' + g[1].map(keyRow).join('') + '</div></div>'; }).join('') + '</div></div></div>';
  }
  function keysHtml() {
    if (S.overlay === 'settings') return keysSheet('Keys: Settings', SETTINGS_KEYS);
    if (S.overlay === 'inbox') return keysSheet('Keys: Waiting', [['Waiting', INBOX_KEYS]]);
    return keysSheet('Keys', HUB_KEYS);
  }
  /* the canvas has no menu root: it borrows the same sheet in a host of its own (? or Esc or a click outside closes it) */
  var keysHost = null;
  function canvasKeys(groups) {
    if (keysHost) { keysHost.remove(); keysHost = null; return; }
    keysHost = document.createElement('div');
    keysHost.className = 'cm-root cm-keyshost';
    keysHost.innerHTML = keysSheet('Keys: canvas', groups);
    document.body.appendChild(keysHost);
    var shut = function () { if (!keysHost) return; keysHost.remove(); keysHost = null; document.removeEventListener('keydown', onk, true); };
    var onk = function (e) { if (e.key === '?' || e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); shut(); } else if (!e.ctrlKey && !e.metaKey && !e.altKey) e.stopImmediatePropagation(); };
    document.addEventListener('keydown', onk, true);
    keysHost.addEventListener('click', function (e) { if (!e.target.closest('.cm-keys')) shut(); });
  }
  /* ---------- settings sheet (misc-7) ---------- */
  var SET_NAV = [['server', 'Daemon'], ['circle-alert', 'Permissions'], ['gauge', 'Usage'], ['coins', 'Cost']];   /* v0 settings sections, S.set.sec indexes them; the rest have nothing to set yet */
  var ACCT_LOOK = { 'Antigravity': 'agy', 'Codex': 'codex' };   /* the colours of a provider; every other account is a Claude one */
  function uLook(p) { return ACCT_LOOK[p[0]] || 'claude'; }
  function uAge(p) { return !p[1] ? '' : (/ h | d /.test(p[1]) ? 'last known ' : 'updated ') + p[1]; }   /* a report older than 15 minutes is only the last one known */
  /* Usage per provider, in this order. Mock numbers: each CLI reports its own limits; Clerse shows the last report and when it came. */
  var USAGE = [
    ['Claude Code', '2 min ago', [['Current session', 'Resets in 3 h 12 min', 34], ['This week, all models', 'Resets Mon 9:00', 21], ['This week, Fable', 'Resets Mon 9:00', 47]]],
    ['Claude 2', '6 min ago', [['Current session', 'Resets in 2 h 20 min', 72], ['This week, all models', 'Resets Thu 14:00', 38]]],   /* a second sign-in of the same CLI has its own limits */
    ['Antigravity', '14 min ago', [['Current session', 'Resets in 1 h 40 min', 58], ['This week', 'Resets Tue 2:00', 12]]],
    ['Codex', '1 h ago', [['5 h limit', 'Resets in 4 h 05 min', 9], ['Weekly limit', 'Resets Sun 18:30', 63]]]];
  /* Cost (ported from the Preview tab, owner 2026-12-07): what the last 30 days would cost at API rates, from each turn's total_cost_usd.
     Mock numbers, seeded so they stay put. Blocks run bottom to top in CSTACK order (Codex, Antigravity, Claude); blk = a block's fill: the Usage colours at full strength, gradients running bottom to top */
  var CPROV = [
    { name: 'Claude Code', k: 'claude', bar: 'var(--accent-out)', blk: 'var(--accent-out)' },
    { name: 'Codex', k: 'codex', bar: 'linear-gradient(90deg,#5B8CFF,#A57BFF)', blk: 'linear-gradient(0deg,#5A88F2 45%,#9479EC)' },
    { name: 'Antigravity', k: 'agy', bar: 'linear-gradient(90deg,#4285F4,#34A853 40%,#FBBC05 70%,#EA4335)', blk: 'linear-gradient(0deg,#4A82E8 0,#4A82E8 38%,#3F92C2 51%,#3C9F8C 62%,#7DB85C 74%,#E4B53A 86%,#E4623F 100%)' }];
  var CDAYS = (function () {   /* $ per harness per day: each level drifts toward a random target, so the graph rolls instead of zig-zagging */
    var d = [[], [], []], s = 7, c = 4, x = 0, a = 0;
    function rnd() { s = (s * 9301 + 49297) % 233280; return s / 233280; }
    for (var i = 0; i < 90; i++) {   /* 90 so the last 30 match the preview's numbers */
      var wk = i % 7 < 5 ? 1 : 0.8, r = rnd(), q = rnd(), t = rnd();
      c = c * 0.72 + (2 + r * 7 + (r > 0.95 ? 30 : 0)) * 0.28;
      x = i < 20 ? 0 : x * 0.72 + (1 + q * 4 + (i > 55 && q > 0.93 ? 35 : 0)) * 0.28;
      a = i < 40 ? 0 : a * 0.72 + (4 + t * 9) * 0.28;
      d[0].push(c * wk); d[1].push(x * wk); d[2].push(a * wk);
    }
    return d.map(function (h) { return h.slice(-30); });
  })();
  var CMODELS = [[0, 'claude-opus-5-5', 0.62], [0, 'claude-fable-5-2', 0.24], [0, 'claude-sonnet-5-5', 0.12], [0, 'claude-haiku-5-5', 0.02],
    [1, 'gpt-5.6-sol', 0.86], [1, 'gpt-5.6-terra', 0.14], [2, 'gemini-4-hydrogen', 1]];   /* [harness, model, share of its harness's cost] */
  var CTOK = { cached: 190e3, uncached: 5.2e3, output: 620 };   /* tokens per API dollar (mock): cached input is cheap, so most of the volume */
  var CBY = [   /* Where it went: [name, details, share of the total], then the rest */
    [[['clerse', '4 chats · 11 branches', 0.44], ['eecs482-p3-pager', '3 chats · 5 branches', 0.21], ['dotfiles', '2 chats', 0.11], ['quickshell-bar', '1 chat · 3 branches', 0.09], ['nvim-config', '2 chats', 0.05]], '9 more canvases'],
    [[['Permission bridge', 'clerse · 4 branches', 0.17], ['Pager eviction bug', 'eecs482-p3-pager · 2 branches', 0.13], ['Stream-json parser', 'clerse', 0.09], ['Waybar to quickshell', 'quickshell-bar · 3 branches', 0.07], ['Resume after crash', 'clerse · 2 branches', 0.06]], '77 more chats']];
  function cSum(a) { return a.reduce(function (x, v) { return x + v; }, 0); }
  function cents(v) { return '$' + v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 }); }   /* table cells: exact */
  function money(v) { return '$' + (v >= 1000 ? (v / 1000).toFixed(1) + 'k' : Math.round(v)); }   /* headlines: a rough number reads faster */
  function ctok(v) { return v >= 1e9 ? (v / 1e9).toFixed(1) + 'B' : v >= 1e6 ? (v / 1e6).toFixed(1) + 'M' : v >= 1e3 ? Math.round(v / 1e3) + 'k' : Math.round(v) + ''; }
  function cday(i, o) { return new Date(Date.now() - (CDAYS[0].length - 1 - i) * 864e5).toLocaleDateString(undefined, o || { month: 'short', day: 'numeric' }); }
  function costHtml() {
    var n = CDAYS[0].length, pt = CDAYS.map(cSum), tot = cSum(pt), per = CTOK.cached + CTOK.uncached + CTOK.output, inp = CTOK.cached + CTOK.uncached;
    var daily = CDAYS[0].map(function (_, i) { return CDAYS[0][i] + CDAYS[1][i] + CDAYS[2][i]; }), max = Math.max.apply(null, daily);
    var h = '<div class="ss">' + cday(0) + ' – ' + cday(n - 1) + ', ' + new Date().getFullYear() + '</div>';
    if (blank()) return h + '<div class="cm-scard" style="margin-top:22px"><div class="cm-uempty">No cost yet. It appears after your first chat.</div></div>';
    /* one column per day, Codex at the bottom, then Antigravity, Claude on top. Heights in px: the column is the day's share of PLOT,
       blocks touch, each gets its share, never under 4px so a small one stays a block */
    var PLOT = 210, GAP = 0, MIN = 4, CSTACK = [1, 2, 0];   /* indexes into CPROV, bottom to top */
    var cols = daily.map(function (d, i) {
      var segs = CSTACK.map(function (j) { return [j, CDAYS[j][i]]; }).filter(function (s) { return s[1] > 0; }), room = d / max * PLOT - GAP * (segs.length - 1);
      return '<div class="cs-col">' + segs.map(function (s) { return '<i style="height:' + Math.max(MIN, Math.round(s[1] / d * room)) + 'px;background:' + CPROV[s[0]].blk + '"></i>'; }).join('') + '</div>'; }).join('');
    var by = S.set.cby, rows;   /* canvas or chat (share of the total), or model (share of its harness), top 5 + the rest */
    if (by < 2) {
      var rest = 1; rows = CBY[by][0].map(function (r) { rest -= r[2]; return { n: r[0], b: r[1], v: tot * r[2] }; });
      rows.push({ n: 'Other', b: CBY[by][1], v: tot * rest, other: 1 });
    } else {
      var all = CMODELS.map(function (m) { return { n: m[1], b: CPROV[m[0]].name, ic: pic(CPROV[m[0]].k), v: pt[m[0]] * m[2] }; })
        .filter(function (m) { return m.v > 0; }).sort(function (a, b) { return b.v - a.v; });
      rows = all.slice(0, 5);
      if (all.length > 5) rows.push({ n: 'Other', b: (all.length - 5) + ' more models', v: cSum(all.slice(5).map(function (m) { return m.v; })), other: 1 });
    }
    var LBL = ['Canvas', 'Section', 'Model'];
    return h + '<div class="cs-top"><div class="cs-big cm-mono">' + money(tot) + '</div></div>' +
      '<div class="cs-provs">' + CPROV.map(function (p, i) {   /* each harness: its share of the total, in its Usage bar colours */
        return '<div class="cs-prov"><div class="h">' + pic(p.k) + '<span>' + p.name + '</span><b class="cm-mono">' + money(pt[i]) + '</b></div>' +
          '<i class="ubar"><i style="width:' + pt[i] / tot * 100 + '%;background:' + p.bar + ';background-size:' + tot / pt[i] * 100 + '% 100%"></i></i>' +
          '<small>' + Math.round(pt[i] / tot * 100) + '% · ' + ctok(pt[i] * per) + ' tokens</small></div>'; }).join('') + '</div>' +
      '<div class="cm-scard cs-toks">' + [['Input · uncached', tot * CTOK.uncached, Math.round(CTOK.uncached / inp * 100) + '% of input'],
        ['Input · cached', tot * CTOK.cached, Math.round(CTOK.cached / inp * 100) + '% of input · saved ' + money(tot * 4.6)], ['Output', tot * CTOK.output, '']].map(function (t) {
        return '<div class="cs-tok"><span>' + t[0] + '</span><b class="cm-mono">' + ctok(t[1]) + '</b><small>' + t[2] + '</small></div>'; }).join('') + '</div>' +
      '<div class="cm-scard cs-chart"><div class="cs-ch"><span>Daily cost</span><div class="cs-leg">' + CPROV.map(function (p) { return '<span>' + pic(p.k) + p.name + '</span>'; }).join('') + '</div></div>' +
        '<div class="cs-plot"><span class="cs-ymax cm-mono">' + money(max) + '</span><div class="cs-cols">' + cols + '</div><div class="cs-tip"></div></div>' +
        '<div class="cs-axis">' + daily.map(function (_, i) { return '<span>' + ((n - 1 - i) % 7 ? '' : '<b>' + cday(i) + '</b>') + '</span>'; }).join('') + '</div></div>' +   /* a date each week back from today */
      '<div class="cs-lb">Where it went<div class="cs-seg">' + LBL.map(function (l, i) { return '<span class="' + (i === by ? 'on' : '') + '" data-act="cby" data-i="' + i + '">' + l + '</span>'; }).join('') + '</div></div>' +
      '<div class="cm-scard"><div class="cs-th"><span>' + LBL[by] + '</span><span>Cost</span><span>Share</span><span>Tokens</span></div>' + rows.map(function (r, i, a) {
        return '<div class="srow cm-urow cs-row' + (r.other ? ' other' : '') + (i === a.length - 1 ? ' last' : '') + '"><div class="a"><span class="n">' + (r.ic || '') + esc(r.n) + '</span><span class="b">' + esc(r.b) + '</span></div>' +
          '<span class="cm-mono c">' + cents(r.v) + '</span><span class="cm-mono s">' + (r.v / tot * 100).toFixed(1) + '%</span><span class="cm-mono s">' + ctok(r.v * per) + '</span></div>'; }).join('') + '</div><div style="height:28px"></div>';
  }
  /* hover the graph: the nearest day gets a faint band (the rest dim), and a summary sits beside it, level with its top. Bound after each render */
  function costHover() {
    var plot = root.querySelector('.cs-plot'); if (!plot) return;
    var tip = plot.querySelector('.cs-tip'), cols = [].slice.call(plot.querySelectorAll('.cs-col')), n = cols.length;
    var avg = cSum(CDAYS.map(cSum)) / n;
    plot.addEventListener('mouseleave', function () { tip.classList.remove('on'); cols.forEach(function (c) { c.classList.remove('on'); }); });
    plot.addEventListener('mousemove', function (e) {
      var r = plot.getBoundingClientRect(), i = 0, best = 1e9;
      cols.forEach(function (c, k) { var b = c.getBoundingClientRect(), d = Math.abs(b.left + b.width / 2 - e.clientX); if (d < best) { best = d; i = k; } c.classList.remove('on'); });
      var v = CDAYS.map(function (d) { return d[i]; }), t = cSum(v), vs = Math.round((t / avg - 1) * 100);
      var col = cols[i], cr = col.getBoundingClientRect(), top = col.lastElementChild ? col.lastElementChild.getBoundingClientRect().top : cr.bottom;
      col.classList.add('on');
      tip.innerHTML = '<div class="hd"><span>' + cday(i, { weekday: 'short', month: 'short', day: 'numeric' }) + '</span><b class="cm-mono">' + cents(t) + '</b></div>' +
        CPROV.map(function (p, j) { return '<div class="row">' + pic(p.k) + '<span class="nm">' + p.name + '</span><span class="cm-mono v">' + cents(v[j]) + '</span><span class="cm-mono p">' + Math.round(v[j] / t * 100) + '%</span></div>'; }).join('') +
        '<div class="ft">' + (vs === 0 ? 'Right on' : '<b class="' + (vs > 0 ? 'up' : 'dn') + '">' + Math.abs(vs) + '% ' + (vs > 0 ? 'above' : 'below') + '</b>') + ' your ' + n + '-day average · ' + cents(avg) + '</div>';
      /* beside the column (right of it, or left past the middle), kept inside the card */
      var x = cr.left + cr.width / 2 < r.left + r.width / 2 ? cr.right - r.left + 10 : cr.left - r.left - 10 - tip.offsetWidth;
      tip.style.left = Math.max(0, Math.min(r.width - tip.offsetWidth, x)) + 'px';
      tip.style.top = Math.max(-8, Math.min(r.height - tip.offsetHeight, top - r.top - 4)) + 'px';
      tip.classList.add('on');
    });
  }
  /* Permissions (the Preview tab design): timeout, what a timeout does, and the tools you always allowed. */
  var WHEN = [['Deny and keep going', 'The agent carries on without it.'], ['Deny and stop', "The turn stops until you're back; if agents work, only the request is denied."]];
  /* a question of the agent: it stays open, or it ends with the approval timeout */
  var ASKS = [['Wait until I answer', 'A question stays open however long it takes. Those of agents a chat started still time out.'], ["Don't wait", 'When the timeout passes, the agent decides and says what it assumed.']];
  /* an agent that wants to read a terminal: it asks each time, or it cannot */
  var READS = [['Ask', 'An agent asks each time and shows you the text first.'], ['Off', 'Agents cannot ask. You can still send them text.']];
  /* the answers to "This folder has its own Claude settings": [canvas, used]. A click changes one */
  var FOLDERS = [['clerse', true], ['dotfiles', false]];
  function foldersShown() { return blank() ? S.newFolders : FOLDERS; }
  var TOOL_IC = { Bash: 'terminal-wide', Edit: 'file-diff', Write: 'file-diff', WebFetch: 'book-open', WebSearch: 'search' };
  var RULES = [['Bash', 'clerse', '14:02'], ['Edit', 'clerse', '13:40'], ['WebFetch', 'dotfiles', '11:15'], ['Write', 'clerse', '10:52'], ['Bash', 'nvim-config', '10:31'],
    ['Edit', 'quickshell-bar', 'Dec 21'], ['WebSearch', 'eecs482-p3-pager', 'Dec 19'], ['Edit', 'eecs482-p3-pager', 'Dec 19'], ['Bash', 'eecs482-p3-pager', 'Dec 18'], ['Write', 'dotfiles', 'Dec 4']];
  function rulesShown() { return blank() ? S.newRules : RULES; }
  /* Built once and kept, like Waiting: render() re-attaches it, so j k only move the highlight and the list never jumps. */
  var PM = null;
  function makePerms() {
    var el = document.createElement('div'); el.className = 'pm';
    var row = 0, open = false, dcur = 0, list = rulesShown(), FIX = 4;   /* FIX: the rows above the always-allowed tools; the folders come after them */
    function rows() { return FIX + list.length + foldersShown().length; }
    function on() { return S.set.zone === 'page'; }
    function draw() {
      var st = S.set, f = (st.timeout - 10) / 110, keep = (el.querySelector('.pm-rules') || {}).scrollTop || 0;
      el.innerHTML = '<div class="cm-scard">' +
        '<div class="srow" data-r="0"><div><div class="a">Approval timeout</div><div class="b">10 to 120 s</div></div>' +
          '<div class="ctl"><div class="slider" data-act="slider"><i class="tr"><i style="width:' + f * 100 + '%"></i></i><i class="th" style="left:calc((100% - 16px) * ' + f + ')"></i></div><span class="cm-mono v">' + st.timeout + ' s</span></div></div>' +
        '<div class="srow" data-r="1"><div><div class="a">Questions</div><div class="b">' + ASKS[st.wait][1] + '</div></div>' +
          '<div class="cs-seg pm-ask">' + ASKS.map(function (w, i) { return '<span class="' + (i === st.wait ? 'on' : '') + '" data-pm="ask" data-i="' + i + '">' + w[0] + '</span>'; }).join('') + '</div></div>' +
        '<div class="srow" data-r="2"><div><div class="a">When the timeout passes</div><div class="b">' + WHEN[st.when][1] + '</div></div>' +
          '<div class="dd' + (open ? ' open' : '') + '"><span class="ddb" data-pm="dd">' + WHEN[st.when][0] + ic('chevron-down', 12) + '</span><div class="ddm">' + WHEN.map(function (w, i) {
            return '<div class="' + (i === st.when ? 'on' : '') + (i === dcur ? ' cur' : '') + '" data-pm="w" data-i="' + i + '"><b>' + w[0] + '</b><span>' + w[1] + '</span></div>'; }).join('') + '</div></div></div>' +
        '<div class="srow last" data-r="3"><div><div class="a">Reading terminals</div><div class="b">' + READS[st.reads][1] + '</div></div>' +
          '<div class="cs-seg pm-ask">' + READS.map(function (w, i) { return '<span class="' + (i === st.reads ? 'on' : '') + '" data-pm="reads" data-i="' + i + '">' + w[0] + '</span>'; }).join('') + '</div></div></div>' +
        '<div class="lb">Always allowed <i>' + list.length + '</i><small>until you remove them</small></div>' +
        '<div class="cm-scard pm-rules">' + (list.length ? list.map(function (r, i) {
          return '<div class="srow rule' + (i === list.length - 1 ? ' last' : '') + '" data-r="' + (i + FIX) + '"><div class="a">' + ic(TOOL_IC[r[0]] || 'wrench', 15) + r[0] + '<span class="w">in ' + esc(r[1]) + '</span></div>' +
            '<div class="ctl"><span class="w">since ' + r[2] + '</span><span class="x" data-pm="x" data-i="' + i + '" title="Remove">' + ic('x', 12) + '</span></div></div>'; }).join('')
          : '<div class="empty">Nothing yet. ' + kbd('a') + ' in Waiting adds one.</div>') + '</div>' +
        '<div class="note">Covers the whole tool in that canvas.</div>' + foldersHtml();
      el.querySelector('.pm-rules').scrollTop = keep;
      mark();
    }
    function foldersHtml() {
      var F = foldersShown(), at = FIX + list.length; if (!F.length) return '';
      return '<div class="lb">Folders\u2019 own Claude settings <i>' + F.length + '</i></div><div class="cm-scard">' + F.map(function (f, i) {
        return '<div class="srow rule' + (i === F.length - 1 ? ' last' : '') + '" data-r="' + (at + i) + '" data-pm="fold" data-i="' + i + '" title="Click to change the answer"><div class="a">' + esc(f[0]) + '</div><span class="pm-said">' + (f[1] ? 'used' : 'left out') + '</span></div>'; }).join('') +
        '</div><div class="note pm-end">Hooks, MCP servers, allow rules, variables, skills and commands a folder brings along. Counts from the next message on.</div>';
    }
    function turnFolder(i) { var f = foldersShown()[i]; if (f) { f[1] = !f[1]; draw(); } }
    function mark() {   /* the highlight shows only while the page has the keys */
      row = Math.max(0, Math.min(rows() - 1, row));
      [].forEach.call(el.querySelectorAll('[data-r]'), function (r) { r.classList.toggle('focus', on() && +r.dataset.r === row); });
      var fo = el.querySelector('.srow.focus'); if (fo) fo.scrollIntoView({ block: 'nearest' });
    }
    function remove(i) {
      var r = list[i]; if (!r) return;
      var rw = el.querySelector('.rule[data-r="' + (i + FIX) + '"]');
      if (rw) { rw.style.height = rw.offsetHeight + 'px'; rw.offsetHeight; rw.classList.add('out'); }
      setTimeout(function () {
        var j = list.indexOf(r); if (j < 0) return; list.splice(j, 1); draw();
        hubPush(r[0] + ' in ' + r[1], function () { list.splice(Math.min(j, list.length), 0, r); draw(); }, function () { var k = list.indexOf(r); if (k >= 0) list.splice(k, 1); draw(); });
        hubToast(r[0] + ' in ' + r[1] + ' asks again. u undoes');
      }, 320);
    }
    function key(k) {
      if (open) {
        var s = step(k, dcur, WHEN.length);
        if (s != null) dcur = s;
        else if (k === 'Enter') { S.set.when = dcur; open = false; }
        else if (k === 'Escape') open = false;
        else return true;
        draw(); return true;
      }
      if (k !== 'd') S.dd = false;   /* ctrl h / ctrl l reach here without key()'s reset */
      if (k === 'j' || k === 'ArrowDown') { row++; mark(); }
      else if (k === 'k' || k === 'ArrowUp') { row--; mark(); }
      else if ((k === 'h' || k === 'l' || k === 'ArrowLeft' || k === 'ArrowRight') && row === 0) { S.set.timeout = Math.max(10, Math.min(120, S.set.timeout + (k === 'h' || k === 'ArrowLeft' ? -5 : 5))); draw(); }
      else if (row === 1 && (k === 'h' || k === 'l' || k === 'ArrowLeft' || k === 'ArrowRight' || k === 'Enter')) { S.set.wait = k === 'Enter' ? 1 - S.set.wait : k === 'l' || k === 'ArrowRight' ? 1 : 0; draw(); }
      else if (row === 3 && (k === 'h' || k === 'l' || k === 'ArrowLeft' || k === 'ArrowRight' || k === 'Enter')) { S.set.reads = k === 'Enter' ? 1 - S.set.reads : k === 'l' || k === 'ArrowRight' ? 1 : 0; draw(); }
      else if (k === 'Enter' && row === 2) { open = true; dcur = S.set.when; draw(); }
      else if (k === 'Enter' && row >= FIX + list.length) turnFolder(row - FIX - list.length);
      else if (k === 'd' && row >= FIX && row < FIX + list.length) { if (twice('dd', k)) remove(row - FIX); }
      else return false;
      return true;
    }
    el.addEventListener('click', function (e) {
      e.stopPropagation();   /* the menu's own click handler never sees these */
      var t = e.target.closest('[data-pm]'), r = e.target.closest('[data-r]');
      if (S.set.zone !== 'page') { S.set.zone = 'page'; render(); }   /* a click here hands the page the keys */
      if (r) row = +r.dataset.r;
      if (t && t.dataset.pm === 'x') return remove(+t.dataset.i);
      if (t && t.dataset.pm === 'w') { S.set.when = +t.dataset.i; open = false; return draw(); }
      if (t && t.dataset.pm === 'dd') { open = !open; dcur = S.set.when; row = 2; return draw(); }
      if (t && t.dataset.pm === 'ask') { S.set.wait = +t.dataset.i; row = 1; return draw(); }
      if (t && t.dataset.pm === 'reads') { S.set.reads = +t.dataset.i; row = 3; return draw(); }
      if (t && t.dataset.pm === 'fold') return turnFolder(+t.dataset.i);
      if (open) { open = false; return draw(); }
      mark();
    });
    el.addEventListener('mousedown', function (e) { if (e.target.closest('[data-act="slider"]')) { row = 0; mark(); } });
    draw();
    return { el: el, list: list, key: key, draw: draw, mark: mark, isOpen: function () { return open; } };
  }
  function mountPerms() {
    var m = root.querySelector('.pm-mount'); if (!m) return;
    if (!PM || PM.list !== rulesShown()) PM = makePerms();
    m.appendChild(PM.el); PM.draw();
  }
  /* another sign-in of the claude CLI: a name and the folder it keeps its settings in. The CLI itself signs in, in a terminal */
  var TAKEN = [['Claude Code', '~/.claude'], ['Claude 2', '~/.claude-2']];
  function addAcctHtml() {
    var st = S.set, f = st.add, field = function (label, k, ph) { return '<label class="srow cm-urow"><span class="a">' + label + '</span><input class="cm-in" data-f="' + k + '" value="' + esc(f[k]) + '" placeholder="' + ph + '" spellcheck="false"></label>'; };
    return '<div class="cm-ulb cm-addac' + (st.zone === 'page' && st.urow === uShown().length ? ' focus' : '') + '" data-act="addac">' + ic('plus', 13) + 'Add a Claude account</div>' +
      (f ? '<div class="cm-scard cm-acform">' + field('Name', 'name', 'Claude 2') + field('Settings folder', 'folder', '/home/you/.claude-2') +
        '<div class="hint">' + (st.addErr ? '<b>' + esc(st.addErr) + '</b>' : '') + '<span>Sign in there first:</span><code>CLAUDE_CONFIG_DIR=&lt;folder&gt; claude auth login</code></div></div>' : '');
  }
  function openAdd(on) { var st = S.set; st.add = on ? { name: '', folder: '' } : null; st.addErr = ''; st.zone = 'page'; st.urow = uShown().length; render(); if (on) root.querySelector('.cm-acform input').focus(); }
  function sendAdd() {
    var st = S.set, f = st.add, dir = f.folder.trim().replace(/\/$/, ''), nm = f.name.trim(), was = TAKEN.filter(function (t) { return t[1] === dir.replace(/^\/home\/[^/]+/, '~'); })[0];
    st.addErr = !nm ? 'An account needs a name' : USAGE.some(function (p) { return p[0] === nm; }) ? 'There is already an account named ' + nm : !dir ? 'Account Claude Code already uses ~/.claude' : was ? 'Account ' + was[0] + ' already uses ' + dir : '';
    if (st.addErr) { render(); return root.querySelector('.cm-acform input[data-f="' + (nm ? 'folder' : 'name') + '"]').focus(); }
    USAGE.splice(USAGE.filter(function (p) { return uLook(p) === 'claude'; }).length, 0, [nm, '', []]); TAKEN.push([nm, dir]); st.ushut.splice(USAGE.length - 1, 0, false); st.add = null; st.urow = 0; render();
  }
  function endRename(keep) {
    var st = S.set, i = st.ren, t = root.querySelector('.cm-ren'), v = t ? t.value.trim() : ''; if (i === null) return; st.ren = null;
    if (keep && v && !USAGE.some(function (p, j) { return j !== i && p[0] === v; })) { if (ACCT_LOOK[USAGE[i][0]]) ACCT_LOOK[v] = ACCT_LOOK[USAGE[i][0]]; TAKEN.forEach(function (x) { if (x[0] === USAGE[i][0]) x[0] = v; }); USAGE[i][0] = v; }
    render();
  }
  /* what still runs in the background on the open canvas: the page hands them over (setShells) as { cmd, place, time(), stop() } */
  var shellsOf = function () { return []; };
  function shellsHtml() {
    var L = shellsOf();
    return '<div class="cm-lb">Running in the background</div><div class="cm-scard cm-bg">' + (L.length ? L.map(function (s, i) {
      return '<div class="srow rule' + (i === L.length - 1 ? ' last' : '') + '"><div class="w"><span class="cm-mono">' + esc(s.cmd) + '</span><small>' + esc(s.place) + '</small></div><span class="t">' + s.time() + '</span><button type="button" data-act="shstop" data-i="' + i + '">Stop</button></div>'; }).join('')
      : '<div class="cm-uempty">None right now.</div>') + '</div>';
  }
  /* no daemon, or not ours: a line over the list with what to do, and the word in the sidebar (null: all is well) */
  var DAEMON = {
    down: { word: 'Daemon stopped', st: 'Stopped', a: "Your canvases can't be opened", b: 'The part of Clerse that runs in the background (clerse-daemon) has stopped.', go: 'Try again', to: 'starting' },
    old: { word: 'Other version runs', st: 'Other version runs', a: 'Clerse was updated', b: '1 reply and 2 agents still run in the old version. The new one starts when they are done; restarting now ends them.', go: 'Restart now', to: 'restarting' },
    restarting: { word: 'Other version runs', st: 'Other version runs', a: 'Clerse was updated', b: 'Restarting\u2026', to: null, ms: 1800 },
    starting: { word: 'Daemon starting', st: 'Starting', a: 'Opening your canvases', b: 'This takes longer than usual. They show as soon as they are ready.', to: null, ms: 1800 } };
  function daemonHtml() {
    var d = DAEMON[S.daemon]; if (!d) return '';
    return '<div class="cm-notice" role="status"><div><div class="a">' + d.a + '</div><div class="b">' + d.b + '</div></div>' + (d.go ? '<button type="button" data-act="dmgo">' + ic('refresh', 14) + d.go + '</button>' : '') + '</div>';
  }
  function daemonIs(k) { S.daemon = k; var d = DAEMON[k]; if (d && d.ms) setTimeout(function () { if (S.daemon === k) daemonIs(d.to); }, d.ms); if (root && root.parentNode) render(); }
  function daemonGo() { var d = DAEMON[S.daemon]; if (d) daemonIs(d.to); }
  function daemonSays(k) { if (k === 'lost') { close(); window.dispatchEvent(new Event('clersemenu:lost')); return; } S.only = null; S.overlay = null; S.list = 'recent'; S.coll = null; S.search = null; daemonIs(k); }
  /* preview only: the rare states of the daemon have no trigger on a page without one */
  function daemonDemo() { return '<div class="cm-demo">Preview what Clerse says when the daemon <button type="button" data-act="dmdemo" data-id="down">has stopped</button>, <button type="button" data-act="dmdemo" data-id="old">is still the old version</button> or <button type="button" data-act="dmdemo" data-id="lost">loses the connection</button></div>'; }
  function settingsSheet() {
    var st = S.set;
    var left = '<div class="cm-sl">' + SET_NAV.map(function (n, i) {
      return '<div class="cm-hit"><div class="sn' + (i === st.sec ? ' cur' : '') + '" data-act="snav" data-i="' + i + '">' + ic(n[0], 15) + '<span>' + n[1] + '</span></div></div>'; }).join('') + '</div>';
    var body = '<div class="cm-sb"><div class="st">' + SET_NAV[st.sec][1] + '</div>' + (st.sec === 1 ? '<div class="ss">How long an agent waits, and what it can do without asking.</div>' : '');
    if (st.sec === 0) body += '<div class="cm-scard" style="margin-top:22px">' + [['Status', S.daemon ? DAEMON[S.daemon].st : 'Running'], ['Canvases and chats', counts()], ['Socket', '$XDG_RUNTIME_DIR/clerse/clerse.sock'], ['Data', '~/.local/share/clerse']].map(function (r, i, a) {
      return '<div class="srow' + (i === a.length - 1 ? ' last' : '') + '"><div class="a">' + r[0] + '</div><span class="cm-mono" style="font-size:12.5px;color:var(--t2)">' + r[1] + '</span></div>'; }).join('') + '</div>' + shellsHtml() + daemonDemo();
    else if (st.sec === 2 && (st.urow = Math.min(st.urow, uShown().length)) >= 0) body += '<div class="ss">Your plan limits, as each provider\'s CLI reports them.</div>' + uShown().map(function (p, pi) {   /* each provider in its own colours; its header folds it */
      var shut = st.ushut[pi], th = uLook(p), none = blank() || !p[2].length;
      return '<div class="cm-ulb u-' + th + (shut ? ' shut' : '') + (st.zone === 'page' && st.urow === pi ? ' focus' : '') + '" data-act="ufold" data-i="' + pi + '">' + ic('chevron-down', 13) + pic(th, 15) +
        (st.ren === pi ? '<input class="cm-in cm-ren" data-f="ren" value="' + esc(p[0]) + '" spellcheck="false" aria-label="Account name">' : '<span class="nm" title="Double-click to rename">' + esc(p[0]) + '</span>') +
        (shut && !none ? uSum(p) : '') + '<small>' + (blank() ? '' : uAge(p)) + '</small></div>' +
        '<div class="cm-ufold' + (shut ? ' shut' : '') + '"><div><div class="cm-scard u-' + th + (/^last/.test(uAge(p)) ? ' old' : '') + '">' + (none ? '<div class="cm-uempty">No report yet.</div>' : p[2].map(function (u, i, a) {
        var pct = uPct(u);
        return '<div class="srow cm-urow' + (i === a.length - 1 ? ' last' : '') + '"><div class="a">' + u[0] + '<span class="b">' + u[1] + '</span></div><div class="ctl">' +
          '<i class="ubar"><i style="width:' + pct + '%"></i></i><span class="cm-mono v">' + pct + '%</span></div></div>'; }).join('')) + '</div></div></div>'; }).join('') + addAcctHtml();
    else if (st.sec === 3) body += costHtml();   /* Cost: read-only, c or a click picks Canvas / Section / Model */
    else body += '<div class="pm-mount"></div>';   /* Permissions: makePerms, attached after render */
    body += '</div><div class="cm-sfoot"><div></div><div class="hs">' +   /* no save step: each change goes to the daemon (settings.set) and is stored in its database (the Data path) */
      '<div class="h" data-act="keys" style="cursor:pointer"><i>' + kbd('?') + '</i><span>keys</span></div></div></div>';
    return '<div class="cm-sheet' + (S.L.vw - 48 < 900 ? ' narrow' : '') + '" data-stop="1">' + left + '<div class="cm-sr2">' + body + '</div></div>';
  }

  /* Settings and the inbox are popups: a rounded sheet over a dim backdrop (over the canvas alone, or over the menu). */
  function inboxSheet() { return '<div class="cm-sheet wtsheet" data-stop="1"><div class="wt-mount"></div></div>'; }
  function sheetHtml() { return '<div class="cm-sheet-wrap" data-act="scrim">' + (S.overlay === 'inbox' ? inboxSheet() : settingsSheet()) + '</div>'; }
  function dismissOverlay() { if (S.only) close(); else { S.overlay = null; render(); } }

  /* ---------- render + events ---------- */
  /* fit::menu: the sidebar shows icons under 960 px */
  function layout() {
    var w = root.clientWidth || window.innerWidth, narrow = w < 960 && !S.wideAnyway, icons = narrow || !S.showSb, sbw = icons ? 64 : 240;
    S.L = { icons: icons, mainW: w - sbw - 16, vw: w, forced: narrow };
  }
  /* Collapse animations: the live element transitions first, the state change and re-render follow. */
  var EASE = 'cubic-bezier(.4,0,.2,1)', DUR = 280, busy = false;
  function still() { return !window.matchMedia || window.matchMedia('(prefers-reduced-motion: reduce)').matches; }
  /* Under 960 px the sidebar starts as icons, but [ / the toggle / an add button still open it (the list
     gives up columns). Before, the toggle did nothing there: in the narrow artifact panel the sidebar never came out. */
  function toggleSb() {
    if (busy) return;
    if (S.L.forced) { S.wideAnyway = true; S.showSb = false; layout(); }
    if (S.showSb) S.wideAnyway = false;
    var on = !S.showSb, sb = root.querySelector('.cm-sidebar'), br = root.querySelector('.cm-brand');
    var fin = function () { S.showSb = on; lsSet('sidebar', on); render(); busy = false; };
    if (still() || !sb || S.L.forced) return fin();
    busy = true;
    var t = 'width ' + DUR + 'ms ' + EASE, from = on ? '64px' : '240px', to = on ? '240px' : '64px';
    /* render the new layout at once, then animate the width from the old size (collapse: labels never linger; expand: they fade in) */
    S.showSb = on; lsSet('sidebar', on); render();
    sb = root.querySelector('.cm-sidebar'); br = root.querySelector('.cm-brand');
    if (!sb || !br) { busy = false; return; }   /* root cause of [ going dead: a throw here left busy = true for good */
    if (on) sb.classList.add('anim', 'exp');
    sb.style.width = br.style.width = from; sb.offsetWidth;
    sb.style.transition = br.style.transition = t; sb.style.width = br.style.width = to;
    setTimeout(function () { busy = false; var q = root.querySelector('.cm-sidebar'), b2 = root.querySelector('.cm-brand'); if (q) { q.classList.remove('anim', 'exp'); q.style.cssText = ''; } if (b2) b2.style.transition = ''; }, DUR + 20);
  }
  /* ---------- undo: the Hub's own stack (the canvas has another). u undoes, ctrl+r redoes: archive, move, collection delete / reorder ---------- */
  var HU = { st: [], rd: [] };
  function hubPush(t, u, r) { HU.st.push({ t: t, u: u, r: r }); HU.rd.length = 0; if (HU.st.length > 60) HU.st.shift(); }
  function hubRun(from, to, verb) {
    var e = from.pop();
    if (!e) S.toast = 'Nothing to ' + verb;
    else { (verb === 'undo' ? e.u : e.r)(); to.push(e); S.toast = (verb === 'undo' ? 'Undid: ' : 'Redid: ') + e.t; }
    hubToast(S.toast);
  }
  function hubToast(t) {
    S.toast = t;
    clearTimeout(S.toastT); S.toastT = setTimeout(function () { S.toast = null; var el = root && root.querySelector('.cm-toast'); if (el) el.remove(); }, 2200);
    render();
  }
  function sbItems() { return root ? root.querySelectorAll('.cm-sidebar .cm-new, .cm-sidebar .cm-nav.cm-hit, .cm-sidebar .cm-daemon') : []; }   /* every sidebar control, top to bottom: + New ... Daemon */
  function render() {
    if (!root) return;
    layout();
    var scrollTop = root.querySelector('.cm-inner');
    scrollTop = scrollTop ? scrollTop.scrollTop : 0;
    var sbOld = root.querySelector('.cm-sb'), sbY = sbOld && S.set.sec === sbSec ? sbOld.scrollTop : 0;   /* a settings page keeps its scroll through a redraw (Cost's Canvas / Section / Model); a new section starts at the top */
    var html;
    if (S.only) {   /* settings or Waiting opened from the canvas rail: the sheet alone, no Clerse frame */
      root.className = 'cm-root cm-only';
      html = sheetHtml();
    } else {
      var sc = homeScreen();   /* the Clerse list is the only screen; Waiting and Settings are overlays (sheetHtml) */
      root.className = 'cm-root';
      html = frame(sc);
      if (S.overlay) html += '<div class="cm-scrim" data-act="scrim"></div>' + sheetHtml();
    }
    if (S.keys) html += keysHtml();
    if (S.fdlg !== null) html += fdlgHtml();
    if (S.toast) html += '<div class="cm-toast" role="status">' + esc(S.toast) + '</div>';
    root.innerHTML = html;
    var sbNew = root.querySelector('.cm-sb'); if (sbNew) { sbNew.scrollTop = sbY; sbSec = S.set.sec; }
    var agx = root.querySelector('.cm-agx'), agKey = agx ? S.list + ':' + S.cur : null;
    if (agx && agKey !== lastAgx) agx.classList.add('pop');   /* the agents chip pops in once per new selection, so re-renders do not replay it */
    lastAgx = agKey;
    placeGhost();
    if (S.overlay === 'inbox') mountWaiting();
    if (S.overlay === 'settings' && S.set.sec === 1) mountPerms();
    if (S.overlay === 'settings' && S.set.sec === 3) costHover();
    if (S.zone === 'side' && !S.only) { var sbi = sbItems(); if (S.sb < 0) S.sb = Math.max(0, [].indexOf.call(sbi, root.querySelector('.cm-sidebar .cm-nav.cur'))); S.sb = Math.min(S.sb, sbi.length - 1);   /* entering starts on the row you are in */ if (sbi[S.sb] && S.kbd) { sbi[S.sb].classList.add('kfoc'); root.classList.add('sbfoc'); } }   /* the focus mark shows only while the keyboard is in use */
    /* icon sidebar + keyboard focus: the focused row shows its hover label, so j k read like the mouse */
    var kf = S.L.icons && S.zone === 'side' && !S.overlay && root.querySelector('.cm-sidebar .cm-nav.kfoc');
    if (kf) extShow(kf); else if (S.L.icons && extNav && !extNav.matches(':hover')) extHide();
    var inner = root.querySelector('.cm-inner');
    if (inner) inner.scrollTop = scrollTop;
    var cur = root.querySelector('.cm-tr.cur');
    if (cur && inner) {
      var a = cur.getBoundingClientRect(), b = inner.getBoundingClientRect();
      if (a.bottom > b.bottom) inner.scrollTop += a.bottom - b.bottom + 12; else if (a.top < b.top) inner.scrollTop -= b.top - a.top + 12;
    }
  }
  function go(screen) {   /* 'home' (the list) or 'inbox' (the Waiting overlay) */
    S.search = null;
    if (screen === 'inbox') { S.overlay = 'inbox'; S.icur = 0; return render(); }
    S.cur = 0; S.overlay = null; S.only = null;
    render();
  }
  function navTo(id) {
    S.coll = null; S.list = 'recent';
    if (id === 'inbox') return go('inbox');
    if (TITLES[id]) S.list = id;
    if (id.indexOf('c:') === 0) S.coll = id.slice(2);
    go('home');
  }
  /* v0 mock: name only. Open question for the owner: does Clerse make the folder, or does New also pick one? */
  function newCanvas(name) {
    var base = (name || '').trim() || 'new-canvas', nm = base, n = 2;
    while (WORKSPACES.concat(ARCHIVE).some(function (w) { return w.name === nm; })) nm = base + '-' + n++;
    WORKSPACES.unshift(W(nm, S.coll || 'Inbox', 0, CC, 'just now'));
    if (S.list === 'archive') S.list = 'recent';
    S.overlay = null; S.search = null; S.cur = 0;
  }
  /* d d on a Recent row: archive it (never a delete); u undoes. */
  /* d d on a collection: delete it; its canvases (Archive too) go back to Inbox. Inbox can't be deleted. u undoes. */
  function delColl(name) {
    if (name === 'Inbox') return hubToast("Inbox can't be deleted");
    var moved = WORKSPACES.concat(ARCHIVE).filter(function (w) { return w.coll === name; });
    var ci = COLLECTIONS.map(function (c) { return c[0]; }).indexOf(name), cRow = COLLECTIONS[ci], ni = S.newColls.indexOf(name);
    function del() { moved.forEach(function (w) { w.coll = 'Inbox'; }); if (ci >= 0) COLLECTIONS.splice(COLLECTIONS.indexOf(cRow), 1); else S.newColls.splice(S.newColls.indexOf(name), 1); if (S.coll === name) S.coll = null; }
    del();
    hubPush('delete collection ' + name, function () { moved.forEach(function (w) { w.coll = name; }); if (ci >= 0) COLLECTIONS.splice(ci, 0, cRow); else S.newColls.splice(ni, 0, name); }, del);
    S.sb = Math.min(S.sb, sbItems().length - 2);
    hubToast('Deleted ' + name + (moved.length ? ', ' + plural(moved.length) + ' moved to Inbox' : '') + ' · u undoes');
  }
  /* << / >> move a collection up / down. Inbox stays first. */
  function moveColl(name, dir) {
    var arr = blank() ? S.newColls : COLLECTIONS, off = blank() ? 1 : 0;   /* blank: Inbox is not in S.newColls */
    var i = collNames().indexOf(name) - off, j = i + dir;
    if (name === 'Inbox' || i < 0 || j < 1 - off || j >= arr.length) return;
    function sw(a, b) { var t = arr[a]; arr[a] = arr[b]; arr[b] = t; }
    sw(i, j); S.sb += dir;
    hubPush('move collection ' + name, function () { sw(i, j); }, function () { sw(i, j); });
    render();
  }
  /* New = folder first, through the SYSTEM folder dialog (the real app: the portal / native picker, then
     project.add with the path). Clerse's own UI never lists folders. This dialog is a mock of that system window. */
  var FTREE = [['Desktop', ['quickshell-bar', 'sketches']], ['Dev', [['Projects', ['clerse', 'cpp-hotpath-ports', 'gitoxide-worktrees', 'gpui-playground', 'notes-app', 'old-experiments', 'qt-rust-bridge', 'rust-ray-tracer']]]],
    ['School', ['eecs482-p3-pager', 'eecs482-p4-fs', 'linalg-notes', 'p5-kernel']], 'dotfiles', 'nvim-config'];
  var FROWS = (function () {   /* flatten: [name, depth, path] */
    var out = [];
    (function walk(list, depth, base) { list.forEach(function (n) { var name = typeof n === 'string' ? n : n[0], path = base + '/' + name; out.push([name, depth, path]); if (typeof n !== 'string') walk(n[1], depth + 1, path); }); })(FTREE, 0, '~');
    return out;
  })();
  function fdlgHtml() {
    var c = S.fdlg, sel = FROWS[c];
    return '<div class="cm-fdlg-wrap" data-act="fdlgx"><div class="cm-fdlg" role="dialog" aria-label="Open Folder" data-stop="1">' +
      '<div class="tb"><span>Open Folder</span></div><div class="bd"><div class="pl">' + ['Home', 'Desktop', 'Documents', 'Downloads', 'Dev'].map(function (p, i) { return '<div' + (i ? '' : ' class="on"') + '>' + p + '</div>'; }).join('') +
      '</div><div class="mn"><div class="crumb">' + esc(sel[2].replace(/\/[^/]*$/, '') || '~') + '</div><div class="tree">' +
      FROWS.map(function (r, i) { return '<div class="tr' + (i === c ? ' cur' : '') + '" data-act="fdrow" data-i="' + i + '" style="padding-left:' + (12 + r[1] * 20) + 'px"><span class="tw">' + (FROWS[i + 1] && FROWS[i + 1][1] > r[1] ? '▾' : '') + '</span>' + ic('folder-closed', 14) + '<span>' + esc(r[0]) + '</span></div>'; }).join('') +
      '</div></div></div><div class="ft"><span class="nm">' + esc(sel[2]) + '</span><span class="b" data-act="fdcancel">Cancel</span><span class="b pri" data-act="fdopen">Open</span></div></div></div>';
  }
  function closeDlg() {
    if (S.fdlg === null) return;
    var d = root.querySelector('.cm-fdlg-wrap'); S.fdlg = null;
    if (d && !still()) startGhost(d, function (r) { return r; }, null, [{ opacity: 1 }, { opacity: 0 }], 160);
    render();
  }
  function fdlgOpen() {
    var r = FROWS[S.fdlg], nm = r[0];
    closeDlg();
    var ex = WORKSPACES.filter(function (w) { return w.name === nm; })[0], ax = ARCHIVE.filter(function (w) { return w.name === nm; })[0];
    if (!ex && !ax) { newCanvas(nm); return render(); }   /* new canvas: the viewed collection, else Inbox */
    if (ax) { ARCHIVE.splice(ARCHIVE.indexOf(ax), 1); ax.last = 'just now'; WORKSPACES.unshift(ax); ex = ax; }   /* archived: restore to Recent first; it keeps its collection */
    S.list = 'recent'; S.coll = null; S.search = null;
    S.cur = Math.max(0, rows().map(function (w) { return w.name; }).indexOf(nm));
    hubToast('Already a canvas in ' + ex.coll + (ax ? ', restored from Archive' : '') + ', opening it');   /* one canvas per folder (project.add returns the existing one) */
    setTimeout(function () { if (root && root.parentNode) openCur(); }, 1100);
  }
  /* Esc or click-away: the field slides back up, then the state clears */
  function cancelField(which) {
    if (S[which] === null) return;
    var inp = root.querySelector('.cm-cinput'), row = inp && inp.closest('.cm-slide');
    S[which] = null;
    if (!row || still()) return render();
    var gi = row.querySelector('input'); if (gi) gi.setAttribute('value', inp.value);
    startGhost(row, null, function (r) { return r.querySelector('.cm-sidebar [data-act="addcoll"]'); }, [{ height: '38px', opacity: 1 }, { height: '0px', opacity: 0 }], 280);
    render();
  }
  /* Close = a ghost copy playing the open in reverse over the final layout. The state is already cleared, so a
     render from the click that caused the close cannot cut it short: render() re-places the ghost and resumes it. */
  var GHOST = null;
  function startGhost(el, into, before, kf, ms) {
    if (GHOST) GHOST.el.remove();
    var g = el.cloneNode(true); g.classList.remove('cm-slide', 'out'); g.classList.add('cm-ghost');
    g.querySelectorAll('input').forEach(function (i) { i.disabled = true; i.tabIndex = -1; });
    GHOST = { el: g, into: into, before: before, kf: kf, ms: ms, t0: performance.now() };
    setTimeout(function () { if (GHOST && GHOST.el === g) { g.remove(); GHOST = null; } }, ms);
  }
  function placeGhost() {
    if (!GHOST) return;
    var g = GHOST, at = performance.now() - g.t0;
    if (at >= g.ms) { g.el.remove(); GHOST = null; return; }
    if (g.into) { var p = g.into(root); if (!p) return; p.appendChild(g.el); }
    else { var b = g.before(root); if (!b) return; b.parentNode.insertBefore(g.el, b); }
    g.el.animate(g.kf, { duration: g.ms, easing: 'cubic-bezier(.32,.72,0,1)', fill: 'forwards' }).currentTime = at;
  }
  function openField(which, sel) { S[which] = ''; render(); var f = root.querySelector(sel); if (f) f.focus(); }
  function addCollection(name) {
    name = (name || '').trim();
    S.addColl = null;
    if (name && collNames().indexOf(name) < 0) { if (blank()) S.newColls.push(name); else COLLECTIONS.push([name, 0, true]); }
    render();
  }
  function onClick(e) {
    if (e.target.closest('.cm-tgl')) return toggleSb();
    if (e.target.closest('.cm-brand') && !S.only) { if (noCanvas()) return hubToast('No canvas yet: + New adds one'); close(); return; } /* the logo goes back to the canvas */
    /* a click puts keyboard focus where it lands: sidebar rows or the list */
    if (!S.overlay && !S.only) {
      var nv = e.target.closest('.cm-sidebar .cm-nav.cm-hit');
      if (nv) { S.zone = 'side'; S.sb = [].indexOf.call(sbItems(), nv); }
      else if (e.target.closest('.cm-main')) S.zone = 'list';
    }
    var el = e.target.closest('[data-act],[data-stop]');
    if (!el || !root.contains(el)) return;
    if (el.dataset.stop && !el.dataset.act) return;
    var a = el.dataset.act, i = +el.dataset.i;
    if (a === 'keys') { S.keys = !S.keys; return render(); }
    if (a === 'keysx') { if (e.target === el) { S.keys = false; render(); } return; }
    if (a === 'scrim') { if (e.target !== el) return; return dismissOverlay(); }
    if (a === 'row') { if (S.cur === i) openCur(); else { S.cur = i; render(); } }
    else if (a === 'nav') navTo(el.dataset.id);
    else if (a === 'canvas') { if (noCanvas()) return hubToast('No canvas yet: + New adds one'); close(); }   /* nothing to switch to */
    else if (a === 'new') { S.fdlg = 0; render(); }   /* New = the system folder dialog; sidebar stays as it is */
    else if (a === 'fdrow') { if (e.detail > 1 && S.fdlg === i) return fdlgOpen(); S.fdlg = i; render(); }   /* double-click opens */
    else if (a === 'fdopen') fdlgOpen();
    else if (a === 'fdcancel' || (a === 'fdlgx' && e.target === el)) closeDlg();
    else if (a === 'addcoll') { if (S.L.icons) { toggleSb();   /* S.L.icons, not !S.showSb: under 960 px the sidebar is icons even when showSb is on, and the field opened hidden */ setTimeout(function () { openField('addColl', '.cm-cinput'); }, DUR + 40); return; } if (S.addColl === null) openField('addColl', '.cm-cinput'); else root.querySelector('.cm-cinput').focus(); }
    else if (a === 'daemon') { S.set.sec = 0; S.set.zone = 'nav'; S.overlay = 'settings'; render(); }
    else if (a === 'settings') { S.set.zone = 'nav'; S.overlay = 'settings'; render(); }   /* last section; the Daemon row opens Daemon */
    else if (a === 'search') { if (S.search == null) S.search = ''; render(); var si0 = root.querySelector('.cm-sinput'); if (si0) si0.focus(); }   /* the bar is a plain filter, like / */
    else if (a === 'snav') { S.set.sec = i; S.set.zone = 'nav'; render(); }
    else if (a === 'cby') { S.set.cby = i; render(); }   /* Cost: Where it went by Canvas / Section / Model */
    else if (a === 'addac') openAdd(!S.set.add);
    else if (a === 'shstop') { var sh = shellsOf()[i]; if (sh) { sh.stop(); render(); } }
    else if (a === 'dmdemo') daemonSays(el.dataset.id);
    else if (a === 'dmgo') daemonGo();
    else if (a === 'ufold' && e.target.closest('.cm-ren')) return;
    else if (a === 'ufold' && e.detail > 1 && e.target.closest('.nm')) { ufold(i, false); S.set.ren = i; render(); var rn = root.querySelector('.cm-ren'); rn.focus(); rn.select(); }
    else if (a === 'ufold') { var was = S.set.zone; S.set.urow = i; S.set.zone = 'page'; if (was !== 'page') render(); ufold(i, !S.set.ushut[i]); }
    else if (a === 'slider') sliderTo(e, el);
  }
  function sliderTo(e, el) {
    var r = el.getBoundingClientRect(), f = Math.max(0, Math.min(1, (e.clientX - r.left - 8) / (r.width - 16)));
    var t = Math.round((10 + f * 110) / 5) * 5; if (t === S.set.timeout) return; S.set.timeout = t; PM.draw();   /* the slider only exists inside Permissions (PM) */
  }
  function onDown(e) {
    var el = e.target.closest('[data-act="slider"]');
    if (!el || !root.contains(el)) return;
    sliderTo(e, el);
    if (S.overlay === 'settings' && S.set.zone !== 'page') { S.set.zone = 'page'; render(); }
    var move = function (ev) { sliderTo(ev, root.querySelector('[data-act="slider"]')); };
    var up = function () { document.removeEventListener('mousemove', move); document.removeEventListener('mouseup', up); };
    document.addEventListener('mousemove', move); document.addEventListener('mouseup', up);
  }
  /* Collapsed sidebar: one overlay pill follows the hovered / focused item (it never clips with the list's scroll). */
  var extEl = null, extNav = null, extTimer = 0;
  function kfocNav() { return root && S.kbd && S.L.icons && S.zone === 'side' && !S.overlay && root.querySelector('.cm-sidebar .cm-nav.kfoc'); }
  function extHide() { clearTimeout(extTimer); extTimer = setTimeout(function () { var kf = kfocNav(); if (kf) return extShow(kf);   /* keyboard focus keeps its label up; the mouse leaving doesn't hide it */ if (extEl) extEl.classList.remove('show'); if (extNav) extNav.classList.remove('hov'); extNav = null; }, 80); }
  function extShow(nav) {
    clearTimeout(extTimer);
    var xt = nav.querySelector('.xt'); if (!xt) return;
    if (!extEl) {
      extEl = document.createElement('div'); extEl.className = 'cm-ext'; extEl.innerHTML = '<div class="xin"></div>';
      extEl.addEventListener('mouseenter', function () { clearTimeout(extTimer); }); extEl.addEventListener('mouseleave', extHide);
      extEl.addEventListener('click', function () { if (extNav) extNav.click(); });
    }
    if (!extEl.parentNode) root.appendChild(extEl);
    if (extNav === nav && extEl.classList.contains('show')) return;
    var was = extEl.classList.contains('show'), inn = extEl.firstChild, instant = still();
    if (extNav && extNav !== nav) extNav.classList.remove('hov');
    extNav = nav; nav.classList.add('hov');
    var r = nav.getBoundingClientRect(), sbr = nav.closest('.cm-sidebar').getBoundingClientRect(), top = r.top + r.height / 2 - 26;
    var w0 = extEl.offsetWidth;
    inn.innerHTML = xt.innerHTML; extEl.style.width = 'auto';
    var w1 = extEl.offsetWidth;
    extEl.style.left = sbr.right + 'px';
    if (was && !instant) {                       /* glide to the new item: top and width ease, the label cross-fades */
      extEl.style.width = w0 + 'px'; void extEl.offsetWidth;
      extEl.style.top = top + 'px'; extEl.style.width = w1 + 'px';
      if (inn.animate) inn.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
    } else {                                     /* open: place, then grow outward */
      extEl.classList.add('nomove'); extEl.style.top = top + 'px'; extEl.style.width = w1 + 'px'; void extEl.offsetWidth; extEl.classList.remove('nomove');
      void extEl.offsetWidth; extEl.classList.add('show');
    }
  }
  function onExtOver(e) {
    var n = e.target.closest && e.target.closest('.cm-sidebar.ic .cm-nav');
    if (n) extShow(n); else if (extNav && !(e.target.closest && e.target.closest('.cm-ext'))) extHide();
  }
  function onInput(e) {
    if (e.target.dataset.f && S.set.add && e.target.dataset.f !== 'ren') S.set.add[e.target.dataset.f] = e.target.value;
    else if (e.target.classList.contains('cm-cinput')) S.addColl = e.target.value;
    else if (e.target.classList.contains('cm-sinput')) { S.search = e.target.value; var p = e.target.selectionStart; render(); var n = root.querySelector('.cm-sinput'); n.focus(); n.setSelectionRange(p, p); }
  }

  /* One key press, as menu_live::key: j/k move, Enter open, Esc back. */
  function key(k) {
    if (k !== 'd') S.dd = false;   /* d d needs two d presses in a row */
    if (k !== S.chev) S.chev = null;   /* so do << and >> */
    if (S.keys) { if (k === 'Escape' || k === '?') { S.keys = false; render(); } return; }   /* the key list is modal: only Esc or ? */
    if (S.fdlg !== null) {   /* the folder dialog is modal: j k move, Enter opens, Esc cancels */
      var fs = step(k, S.fdlg, FROWS.length);
      if (fs != null) { S.fdlg = fs; return render(); }
      if (k === 'Enter') return fdlgOpen();
      if (k === 'Escape') return closeDlg();
      return;
    }
    if (k === '?') { S.keys = true; return render(); }   /* every view; typing ? in a field never gets here */
    if (S.overlay === 'settings') return setKey(k);
    if (k === '[') { if (!S.only && !S.overlay) toggleSb(); return; }   /* only where a sidebar is on screen */
    var dn = k === 'j' || k === 'ArrowDown', up = k === 'k' || k === 'ArrowUp';
    if (k === 'Escape') { if (S.overlay === 'inbox') return dismissOverlay(); if (S.vis != null) { S.marks = picked(); S.vis = null; return render(); } if (S.marks.length || S.cutL.length) { S.marks = []; S.cutL = []; return render(); } if (S.search != null) { S.search = null; return render(); } return; }   /* Esc: ends v, then clears marks and the cut */   /* v0: Esc never leaves the Hub list for the canvas */
    if (S.zone === 'side' && !S.overlay) {   /* sidebar focus: j k move between its rows, Enter opens one and hands focus back to the list */
      var sbi = sbItems();
      if (dn || up) { S.sb = step(k, S.sb, sbi.length); return render(); }
      if (k === 'Enter') { var it = sbi[S.sb]; S.zone = 'list'; if (it) it.click(); else render(); return; }
      if (k === 'd') {   /* d d deletes the focused collection */
        var cid = sbi[S.sb] && sbi[S.sb].dataset.id;
        if (!cid || cid.indexOf('c:') !== 0) { S.dd = false; return; }
        if (!twice('dd', k)) return;
        return delColl(cid.slice(2));
      }
      if (k === '<' || k === '>') {   /* << up, >> down */
        var mid = sbi[S.sb] && sbi[S.sb].dataset.id;
        if (!mid || mid.indexOf('c:') !== 0) return;
        if (!twice('chev', k)) return;
        return moveColl(mid.slice(2), k === '<' ? -1 : 1);
      }
      if (k === 'p') { var pid = sbi[S.sb] && sbi[S.sb].dataset.id; if (pid && pid.indexOf('c:') === 0) return paste(pid.slice(2)); return hubToast('Paste goes into a collection'); }
      if (k === '/' || k === ' ' || k === 'v' || k === 'x') return;
    }
    if (k === 'u') { if (!(S.overlay === 'inbox' && WT && WT.key(k))) hubRun(HU.st, HU.rd, 'undo'); return; }
    if (k === '/') { if (!S.overlay) { S.search = ''; render(); var si = root.querySelector('.cm-sinput'); if (si) si.focus(); } return; }
    if (!S.overlay) {   /* settings returned above, so an overlay here is Waiting */
      var r = rows();
      if (dn || up) S.cur = step(k, S.cur, r.length);
      else if (k === 'Enter') return openCur();
      else if (k === 'd') { if (!twice('dd', k)) return; if (S.list === 'archive' || !r.length) return; return archiveMany(targets()); }
      else if (S.list === 'archive' && (k === ' ' || k === 'v' || k === 'x' || k === 'p')) return;   /* Archive: no marking or moving */
      else if (k === ' ') { var mo = wsOf(r[S.cur]); if (!mo) return; var mi = S.marks.indexOf(mo); if (mi >= 0) S.marks.splice(mi, 1); else S.marks.push(mo); S.cur = Math.min(r.length - 1, S.cur + 1); }
      else if (k === 'v') { if (S.vis == null) S.vis = S.cur; else { S.marks = picked(); S.vis = null; } }
      else if (k === 'x') { var t = targets(); if (!t.length) return; S.cutL = t; S.marks = []; S.vis = null; return hubToast('Cut ' + plural(t.length) + ': go to a collection and press p'); }
      else if (k === 'p') { if (S.coll) return paste(S.coll); return hubToast('Paste goes into a collection: ctrl h, pick one, p'); }
      else return false;
    } else {
      if (!WT || !WT.key(k)) return false;
      return;
    }
    render();
  }
  /* Enter / Open on a thread or workspace: tell the host, then close. */
  function openCur() {
    var name = null;
    if (S.overlay === 'inbox') { var p0 = pendingShown()[S.icur]; if (p0) { name = p0.path[1]; if (p0.kind === 'folder') window.dispatchEvent(new CustomEvent('clersemenu:folder')); } }
    else { var r = rows(); if (r[S.cur]) name = r[S.cur].name; }
    if (name == null && blank()) return;
    openedArch = S.list === 'archive' && !S.overlay ? name : null;   /* opening does not restore; a send does (noteSend) */
    if (typeof onOpenThread === 'function') onOpenThread(name);
    if (S.overlay === 'inbox') lastFocus = null;   /* a Waiting entry selected its chat: focus back in the text box you came from would select the old one again */
    close();
  }
  /* Usage: fold or open a provider in place (no redraw, so it animates); i < 0 only moves the highlight */
  function uShown() { return blank() ? USAGE.slice(0, 1) : USAGE; }   /* only the harnesses you have: Blank assumes just Claude Code */
  function uPct(u) { return blank() ? 0 : u[2]; }
  function uSum(p) { return '<span class="sum cm-mono">' + p[2].map(function (u) { return uPct(u) + '%'; }).join(' \u00b7 ') + '</span>'; }   /* a folded provider's percentages, after its name */
  function ufold(i, shut) {
    var st = S.set; if (i >= 0) st.ushut[i] = shut;
    [].forEach.call(root.querySelectorAll('.cm-ulb'), function (h, j) {
      if (j === uShown().length) return h.classList.toggle('focus', st.zone === 'page' && j === st.urow);   /* the add row */
      h.classList.toggle('focus', st.zone === 'page' && j === st.urow);
      h.classList.toggle('shut', st.ushut[j]); h.nextElementSibling.classList.toggle('shut', st.ushut[j]);
      var p = uShown()[j], sum = h.querySelector('.sum');   /* folded: the percentages sit after the name */
      if (sum) sum.remove();
      if (st.ushut[j] && !blank() && p[2].length) h.querySelector('small').insertAdjacentHTML('beforebegin', uSum(p));
    });
  }
  function setKey(k) {
    var st = S.set;
    if (st.zone === 'page' && PM && PM.isOpen()) return PM.key(k);   /* the timeout choice is open: it has the keys */
    if (k === 'Escape') { if (st.zone === 'page') { st.zone = 'nav'; return render(); } return dismissOverlay(); }   /* Esc: page -> sections -> closed */
    /* two places, like the Clerse list: the section list (j k pick a section) and the page (j k pick a setting).
       l, Enter or ctrl l go into the page; Esc or ctrl h come back. Permissions and Usage have rows; Daemon is read-only. */
    var hasRows = st.sec === 1 || st.sec === 2;   /* Daemon and Cost are read-only */
    if (st.zone !== 'page') {
      var ss = step(k, st.sec, SET_NAV.length);
      if (ss != null) st.sec = ss;
      else if (k === 'c' && st.sec === 3) st.cby = (st.cby + 1) % 3;   /* Cost: Canvas -> Section -> Model */
      else if ((k === 'l' || k === 'ArrowRight' || k === 'Enter' || k === 'ctrl l') && hasRows) st.zone = 'page';
      else return false;
      return render();
    }
    if (k === 'ctrl h') { st.zone = 'nav'; return render(); }
    if (st.sec === 2) {   /* Usage: j k pick a provider, Enter or space folds it, h folds, l opens */
      var us = step(k, st.urow, uShown().length + 1);
      if (us != null) st.urow = us;
      else if (st.urow === uShown().length) { if (k === 'Enter' || k === ' ') return openAdd(!st.add); return false; }
      else if (k === 'Enter' || k === ' ') return ufold(st.urow, !st.ushut[st.urow]);
      else if (k === 'h' || k === 'ArrowLeft') return ufold(st.urow, true);
      else if (k === 'l' || k === 'ArrowRight') return ufold(st.urow, false);
      else return false;
      return ufold(-1);
    }
    if (PM && PM.key(k)) return;
    if (k === 'u') return hubRun(HU.st, HU.rd, 'undo');   /* puts back a removed always-allowed tool */
    return false;
  }
  function onKey(e) {
    if (!root || !root.parentNode || fadeOut) return;   /* fading out: keys belong to the canvas again */
    if (e.key === "`" && !e.ctrlKey && !e.metaKey && !e.altKey) return;   /* the bottom bar's backtick toggle (switcher.js) takes this key */
    if (!S.kbd && !/^(Shift|Control|Alt|Meta)$/.test(e.key)) { S.kbd = true; if (!/^(INPUT|TEXTAREA)$/.test(e.target.tagName)) render(); }   /* back to the keyboard: the focus mark returns. Not while typing in a field: the redraw would replace it, and focusout cancels a new-collection name */
    var k = e.key, t = e.target;
    if (e.isComposing) return;
    if (t && t.tagName === 'TEXTAREA' && t.closest('.wt')) return;   /* the deny-with-a-reason box types normally; its Enter / Esc are handled in Waiting */
    /* no command palette in v0 (owner): ctrl k and : open nothing */
    if (e.ctrlKey && !e.metaKey && !e.altKey && k.toLowerCase() === 'r' && !(t && t.tagName === 'INPUT')) { e.preventDefault(); e.stopImmediatePropagation(); hubRun(HU.rd, HU.st, 'redo'); return; }
    if (e.ctrlKey && !e.metaKey && !e.altKey && /^[hl]$/i.test(k) && S.overlay === 'settings' && !S.keys) { e.preventDefault(); e.stopImmediatePropagation(); setKey('ctrl ' + k.toLowerCase()); return; }   /* settings: sections / page */
    if (e.ctrlKey && !e.metaKey && !e.altKey && /^[hl]$/i.test(k) && !S.overlay && !S.only && !(t && t.tagName === 'INPUT')) {
      e.preventDefault(); e.stopImmediatePropagation(); /* sidebar focus returns to the row it was on, not the current list */ S.zone = k.toLowerCase() === 'h' ? 'side' : 'list'; S.dd = false; render(); return;   /* Ctrl+H sidebar, Ctrl+L the list */
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.stopImmediatePropagation();
    if (t && t.classList && t.classList.contains('cm-cinput')) {
      if (k === 'Enter') addCollection(t.value); else if (k === 'Escape') cancelField('addColl');
      return;
    }
    if (t && t.dataset && t.dataset.f) {   /* the fields of Settings > Usage */
      if (t.dataset.f === 'ren') { if (k === 'Enter') endRename(true); else if (k === 'Escape') endRename(false); }
      else if (k === 'Escape') openAdd(false);
      else if (k === 'Enter') { if (t.dataset.f === 'name' && !S.set.add.folder) root.querySelector('.cm-acform input[data-f="folder"]').focus(); else sendAdd(); }
      return;
    }
    if (t && t.tagName === 'INPUT') {
      if (k === 'Escape') { S.search = null; render(); e.stopPropagation(); } else if (k === 'Enter') { t.blur(); } else if (k === 'ArrowDown') { t.blur(); }
      return;
    }
    if (key(k) !== false) { e.preventDefault(); e.stopPropagation(); }
  }

  /* ---------- public api ---------- */
  var lastFocus = null;
  function open(screen, sec) {   /* sec: a settings section to land on (the canvas's /usage opens Usage); for home, the row the cursor starts on */
    if (screen === 'settings' && sec != null) { S.set.sec = sec; S.set.zone = 'nav'; }
    if (!(root && root.parentNode)) lastFocus = document.activeElement;
    if (!root) {
      root = document.createElement('div');
      root.addEventListener('click', onClick);
      root.addEventListener('mousedown', onDown);
      root.addEventListener('mouseover', onExtOver);
      root.addEventListener('mouseleave', extHide);
      root.addEventListener('focusin', function (e) { var n = e.target.closest && e.target.closest('.cm-sidebar.ic .cm-nav'); if (n) extShow(n); });
      /* drag canvas rows (or the marked ones) onto a sidebar collection */
      var dropOn = function (e) { return S.drag && e.target.closest && e.target.closest('.cm-sidebar .cm-nav[data-id^="c:"]'); };
      var clearDrop = function () { [].forEach.call(root.querySelectorAll('.cm-nav.drop'), function (n) { n.classList.remove('drop'); }); };
      /* mouse in use: drop every keyboard-only mark (sidebar focus ring, pinned label); j k pick up where they were */
      root.addEventListener('mousemove', function (e) {
        if (!S.kbd || Math.abs(e.movementX) + Math.abs(e.movementY) < 3) return;   /* a real hand move, not jitter */
        S.kbd = false;
        [].forEach.call(root.querySelectorAll('.kfoc'), function (n) { n.classList.remove('kfoc'); }); root.classList.remove('sbfoc');
        if (extNav && !extNav.matches(':hover')) extHide();
      });
      root.addEventListener('mousedown', function () { if (S.kbd) { S.kbd = false; [].forEach.call(root.querySelectorAll('.kfoc'), function (n) { n.classList.remove('kfoc'); }); root.classList.remove('sbfoc'); if (extNav && !extNav.matches(':hover')) extHide(); } });
      root.addEventListener('dragstart', function (e) {
        var tr = e.target.closest && e.target.closest('.cm-tr[draggable]'); if (!tr) return;
        var o = wsOf(rows()[+tr.dataset.i]), pk = picked();
        S.drag = pk.indexOf(o) >= 0 ? pk : [o];
        e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', S.drag.map(function (x) { return x.name; }).join(', '));
      });
      root.addEventListener('dragover', function (e) { var n = dropOn(e); if (!n) return; e.preventDefault(); if (!n.classList.contains('drop')) { clearDrop(); n.classList.add('drop'); } });
      root.addEventListener('dragleave', function (e) { var n = dropOn(e); if (n && !n.contains(e.relatedTarget)) n.classList.remove('drop'); });
      root.addEventListener('drop', function (e) {
        var n = dropOn(e); if (!n) return; e.preventDefault(); clearDrop();
        var name = n.dataset.id.slice(2), objs = S.drag.filter(function (o) { return o.coll !== name; }); S.drag = null;
        if (!objs.length) return hubToast('Already in ' + name);
        S.cutL = S.cutL.filter(function (o) { return objs.indexOf(o) < 0; }); moveTo(objs, name);
      });
      root.addEventListener('dragend', function () { S.drag = null; clearDrop(); });
      root.addEventListener('focusout', function (e) {
        extHide();
        /* click-away cancels a name field; Enter already cleared its state, so this is a no-op then */
        if (e.target.classList && e.target.classList.contains('cm-ren')) setTimeout(function () { endRename(true); }, 0);
        if (e.target.classList && e.target.classList.contains('cm-cinput')) setTimeout(function () { cancelField('addColl'); }, 0);
      });
      root.addEventListener('input', onInput);
    }
    S.overlay = screen === 'settings' || screen === 'inbox' ? screen : null;
    S.only = screen === 'settings' || screen === 'inbox' ? screen : null;
    if (!S.only) window.dispatchEvent(new Event('clersemenu:home'));
    if (screen === 'settings') S.set.zone = 'nav';   /* settings reopens on the last section (Daemon the first time) */
    root.dataset.enter = '1'; setTimeout(function () { if (root) delete root.dataset.enter; }, 450);
    S.cur = screen === 'home' && sec || 0; S.icur = 0; S.search = null; S.list = 'recent'; S.addColl = null; S.fdlg = null; S.keys = false; S.kbd = true; S.zone = 'list'; S.sb = -1; S.marks = []; S.cutL = []; S.vis = null;
    if (fadeOut) { fadeOut.cancel(); fadeOut = null; }   /* reopened mid-fade: keep it */
    root.style.pointerEvents = '';
    var fresh = !root.parentNode;
    document.body.appendChild(root);
    if (fresh && !still() && root.animate) root.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 170, easing: 'cubic-bezier(.2,0,0,1)' });   /* canvas <-> Clerse: a soft cross-fade, nothing moves */
    if (!tickTimer) tickTimer = setInterval(tickPills, 1000);
    render();
  }
  var tickTimer = null;
  var fadeOut = null;
  function close() {
    if (tickTimer) { clearInterval(tickTimer); tickTimer = null; }
    try { window.dispatchEvent(new Event('clersemenu:close')); } catch (e) {}
    S.only = null; S.overlay = null;
    if (root && root.parentNode && !fadeOut) {
      if (still() || !root.animate) root.parentNode.removeChild(root);
      else {
        root.style.pointerEvents = 'none';
        fadeOut = root.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, easing: 'ease-out' });
        fadeOut.onfinish = function () { fadeOut = null; root.style.pointerEvents = ''; if (root.parentNode) root.parentNode.removeChild(root); };
      }
    }
    if (lastFocus && lastFocus.focus && document.contains(lastFocus)) lastFocus.focus();
    lastFocus = null;
  }
  S.pending = pendingFresh();
  var lastPending = PENDING.length;
  function pendingCount() { return blank() ? 0 : S.pending.length; }
  function emitPending() {
    var n = pendingCount();
    if (n === lastPending) return;
    lastPending = n;
    window.dispatchEvent(new CustomEvent('clersemenu:pending', { detail: n }));
  }
  window.addEventListener('resize', function () { if (root && root.parentNode) render(); });
  // window capture runs before any document capture listener, so the menu is modal for keys.
  window.addEventListener('keydown', onKey, true);
  window.ClerseMenu = { open: open, close: close, canvasKeys: canvasKeys,
    set shells(f) { shellsOf = f; }, get daemon() { return S.daemon; }, folderAnswered: function (used) { var f = foldersShown()[0]; if (f) f[1] = used; S.pending = S.pending.filter(function (p) { return p.kind !== 'folder'; }); WT = null; S.icur = 0; emitPending(); }, get waits() { return S.set.wait === 0; }, get readsTerminals() { return S.set.reads === 0; },
    setData: function (d) { DATA = d === 'blank' ? 'blank' : 'filled'; WORKSPACES = DATA === 'blank' ? BLANK_WS : FILLED_WS; ARCHIVE = DATA === 'blank' ? BLANK_AR : FILLED_AR; S.cur = 0; S.icur = 0; emitPending(); if (root && root.parentNode) render(); },
    get pending() { return pendingCount(); },
    resetInbox: function () { S.pending = pendingFresh(); WT = null; S.icur = 0; emitPending(); if (root && root.parentNode) render(); },   /* the looks demos put the inbox back after deciding in it */
    get data() { return DATA; },
    /* the canvas sent a message: an archived canvas opened from Archive goes back to Recent, keeping its collection */
    noteSend: function () {
      if (!openedArch) return;
      var w = ARCHIVE.filter(function (x) { return x.name === openedArch; })[0]; openedArch = null;
      if (w) { ARCHIVE.splice(ARCHIVE.indexOf(w), 1); w.last = 'just now'; WORKSPACES.unshift(w); }
    },
    get onOpenThread() { return onOpenThread; }, set onOpenThread(f) { onOpenThread = f; } };
})();
