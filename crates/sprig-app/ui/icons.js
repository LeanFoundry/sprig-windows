/* Icon set: stroke icons on a 16x16 grid. SprigUI.icon(name, size?) returns an SVG string. */
(function () {
  'use strict';
  const P = {
    back: '<path d="M13 8H3.5M7.5 4 3.5 8l4 4"/>',
    forward: '<path d="M3 8h9.5M8.5 4l4 4-4 4"/>',
    reload: '<path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.8v3h-3"/>',
    stop: '<path d="M4 4l8 8M12 4l-8 8"/>',
    close: '<path d="M4 4l8 8M12 4l-8 8"/>',
    plus: '<path d="M8 3v10M3 8h10"/>',
    minus: '<path d="M3 8h10"/>',
    lock: '<rect x="3.5" y="7" width="9" height="6.5" rx="1.6"/><path d="M5.6 7V5.4a2.4 2.4 0 0 1 4.8 0V7"/>',
    search: '<circle cx="7" cy="7" r="4.2"/><path d="M10.2 10.2l3.3 3.3"/>',
    globe: '<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c2.2 2.2 2.2 8.8 0 11M8 2.5c-2.2 2.2-2.2 8.8 0 11"/>',
    dots: '<circle class="fill" cx="3.5" cy="8" r="1.2"/><circle class="fill" cx="8" cy="8" r="1.2"/><circle class="fill" cx="12.5" cy="8" r="1.2"/>',
    'star-fill': '<path class="fill" d="M8 2.4l1.7 3.5 3.8.5-2.8 2.7.7 3.8L8 11l-3.4 1.9.7-3.8L2.5 6.4l3.8-.5z"/>',
    download: '<path d="M8 2.5v7.2M5 7l3 3 3-3M3 12.8h10"/>',
    speaker: '<path d="M2.8 6.3h2.3L8.4 3.8v8.4L5.1 9.7H2.8z"/><path d="M10.6 5.8a3.3 3.3 0 0 1 0 4.4"/>',
    warning: '<path d="M8 2.6 14 13H2z"/><path d="M8 6.6v3M8 11.3v.1"/>',
    moon: '<path d="M12.6 9.6A5.2 5.2 0 0 1 6.4 3.4a5.2 5.2 0 1 0 6.2 6.2z"/>',
    chevdown: '<path d="M4 6l4 4 4-4"/>',
    chevup: '<path d="M4 10l4-4 4 4"/>',
    chevright: '<path d="M6 4l4 4-4 4"/>',
    check: '<path d="M3.5 8.5l3 3 6-7"/>',
    clock: '<circle cx="8" cy="8" r="5.5"/><path d="M8 4.8V8l2.1 1.4"/>',
    tab: '<rect x="2.5" y="3.5" width="11" height="9" rx="1.6"/><path d="M2.5 6.4h11"/>',
    arrow: '<path d="M5 11l6-6M6 5h5v5"/>',
    puzzle: '<path d="M6 3.5h2a1.5 1.5 0 0 1 3 0h2v3.3a1.5 1.5 0 0 0 0 3V13.5H9.7a1.5 1.5 0 0 0-3 0H3V10a1.5 1.5 0 0 0 0-3V3.5z"/>',
    folder: '<path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.7h4.5a1 1 0 0 1 1 1V11.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z"/>',
    external: '<path d="M9 3h4v4M13 3 7.5 8.5M11 9.5V12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h2.5"/>',
    trash: '<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8h5.8l.6-8"/>',
    bell: '<path d="M4 11V7.5a4 4 0 0 1 8 0V11l1 1.3H3zM6.8 14h2.4"/>',
    camera: '<rect x="2" y="4.5" width="9" height="7" rx="1.6"/><path d="M11 7.2l3-1.7v5L11 8.8"/>',
    mic: '<rect x="6" y="2.5" width="4" height="7" rx="2"/><path d="M3.8 8a4.2 4.2 0 0 0 8.4 0M8 12.2v1.8"/>',
    pin: '<path d="M6 2.5h4l-.6 4 2 2.3H4.6l2-2.3zM8 8.8v4.7"/>',
    star: '<path d="M8 2.4l1.7 3.5 3.8.5-2.8 2.7.7 3.8L8 11l-3.4 1.9.7-3.8L2.5 6.4l3.8-.5z"/>',
    // 10x10 window control glyphs (own viewBox, see icon())
    wmin: '<path d="M1 5h8"/>',
    wmax: '<rect x="1.5" y="1.5" width="7" height="7" rx="0.8"/>',
    wrestore: '<rect x="1.5" y="3.2" width="5.3" height="5.3" rx="0.8"/><path d="M3.4 3.2V2.3a.8.8 0 0 1 .8-.8h3.5a.8.8 0 0 1 .8.8v3.5a.8.8 0 0 1-.8.8h-.9"/>',
    wclose: '<path d="M1.3 1.3l7.4 7.4M8.7 1.3 1.3 8.7"/>',
  };
  const SMALL = new Set(['wmin', 'wmax', 'wrestore', 'wclose']);

  window.SprigUI.icon = function (name, size) {
    const body = P[name];
    if (!body) return '';
    const vb = SMALL.has(name) ? 10 : 16;
    const px = size || (vb === 10 ? 10 : 16);
    return '<svg class="ic" viewBox="0 0 ' + vb + ' ' + vb + '" width="' + px + '" height="' + px + '" aria-hidden="true">' + body + '</svg>';
  };
})();
