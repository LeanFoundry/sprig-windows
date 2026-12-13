/* Site settings: autoplay, what sites may use by default, and the sites with their own answers. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  const LABEL = { notifications: 'Notifications', camera: 'Camera', microphone: 'Microphone', location: 'Location', clipboard: 'Clipboard', 'motion sensors': 'Motion sensors',
    'automatic downloads': 'Automatic downloads', 'file editing': 'File editing', autoplay: 'Autoplay', fonts: 'Fonts', 'midi devices': 'MIDI devices', 'window management': 'Window management', 'storage and other': 'Storage and other' };
  const DESC = {
    notifications: 'Messages a site shows outside its tab.',
    camera: 'Video calls and photos.',
    microphone: 'Voice calls and recordings.',
    location: 'Where you are, from Windows location services.',
    clipboard: 'Reading what you copied.',
    'motion sensors': 'Device movement and orientation.',
    'automatic downloads': 'Several downloads at once without a click for each.',
    'file editing': 'Saving changes to files you opened in the site.',
    autoplay: 'Playing sound or video without a click.',
    fonts: 'Using the fonts installed on this computer.',
    'midi devices': 'Full control of connected MIDI instruments.',
    'window management': 'Placing windows across your screens.',
    'storage and other': 'Keeping site data from being cleared when space runs low, and requests Sprig cannot name.',
  };
  const WORD = { ask: 'Ask', allow: 'Allow', block: 'Block' };
  const perms = () => St.data.site_perms || { kinds: [], sites: {} };

  function select(value, opts, label, onchange) {
    const s = h('select', { class: 'select', 'aria-label': label }, opts.map(([v, t]) => h('option', { value: v }, t)));
    s.value = value;
    s.addEventListener('change', () => onchange(s.value));
    return s;
  }

  function defaultRow(k) {
    return {
      label: LABEL[k.kind] || k.kind, desc: DESC[k.kind] || '', kw: 'permission site default ' + k.kind, key: 'site_perms',
      ctl: () => select(k.default, [['ask', 'Ask'], ['allow', 'Allow'], ['block', 'Block']], LABEL[k.kind] || k.kind, (v) => {
        k.default = v;
        post({ cmd: 'site-default', kind: k.kind, decision: v });
      }),
    };
  }

  function siteRow(host, answers) {
    const list = Object.keys(answers).map((k) => (LABEL[k] || k) + ': ' + WORD[answers[k]]).join(', ');
    return {
      label: host, desc: list, kw: 'site permission allowed blocked ' + host,
      ctl: () => h('button', { class: 'btn small', onclick: () => { post({ cmd: 'site-forget', host }); delete perms().sites[host]; St.render(true); } }, 'Reset'),
    };
  }

  St.addSection({
    id: 'sites', label: 'Site settings',
    rows: () => {
      const p = perms();
      const hosts = Object.keys(p.sites).sort();
      return [
        {
          label: 'Play videos and sound only when clicked', desc: 'Videos and audio wait until you press play. Muted background videos wait too.',
          kw: 'autoplay video audio sound media play', key: 'block_autoplay', ctl: () => St.switchCtl('block_autoplay', 'Play videos and sound only when clicked'),
        },
        { label: 'What sites may use', desc: 'Used when a site has no setting of its own. Everything starts blocked; Ask shows a prompt the first time a site wants it. Allow one site from the icon at the start of the address field.', kw: 'permission default' },
        ...p.kinds.map(defaultRow),
        { label: 'Sites with their own settings', desc: hosts.length ? '' : 'None yet. A site gets one when you answer its prompt or change it from the address field.', kw: 'site permission allowed blocked exceptions' },
        ...hosts.map((host) => siteRow(host, p.sites[host])),
      ];
    },
  });
})();
