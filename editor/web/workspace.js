export const EXAMPLE = `equipment TK101:
  type: tank
  label: "Feed tank"
  at: (1, 2)
  ports:
    out: east

equipment P101:
  type: pump_centrifugal
  label: "Feed pump"
  at: (4, 2)
  ports:
    in: west
    out: east

valve FCV101:
  type: control_valve
  label: "Control valve"
  at: (7, 2)
  ports:
    in: west
    out: east

instrument PI101:
  type: pressure_indicator
  label: "PI\\n101"
  attach: P101

line L101:
  class: process
  from: TK101.out
  to: P101.in

line L102:
  class: process
  from: P101.out
  to: FCV101.in
`;

const menus = [...document.querySelectorAll('.menus details')];
const commands = [...document.querySelectorAll('[data-command]')];
const dividers = [...document.querySelectorAll('[data-document-divider]')];

export function bindMenus(control) {
  function closeMenus(except) {
    for (const menu of menus) {
      if (menu !== except) menu.open = false;
    }
  }

  for (const menu of menus) {
    menu.querySelector('summary').addEventListener('click', () => closeMenus(menu));
  }

  for (const button of commands) {
    button.addEventListener('click', () => {
      const summary = button.closest('details').querySelector('summary');
      closeMenus();
      summary.focus();
      control(button.dataset.command).click();
    });
  }

  document.addEventListener('pointerdown', (event) => {
    if (!event.target.closest('.menus')) closeMenus();
  });
  document.addEventListener('focusin', (event) => {
    if (!event.target.closest('.menus')) closeMenus();
  });
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape') return;
    const open = menus.find((menu) => menu.open);
    if (!open) return;
    closeMenus();
    open.querySelector('summary').focus();
    event.preventDefault();
  });
}

export function updateMenus(control, onHome, copy) {
  for (const divider of dividers) divider.hidden = onHome;
  for (const menu of menus) {
    if (menu.hasAttribute('data-editor-menu')) menu.hidden = onHome;
  }
  for (const item of commands) {
    const id = item.dataset.command;
    const target = control(id);
    item.disabled = target.disabled;
    if (id === 'linked-file') item.hidden = target.hidden;
    if (id === 'save' || id === 'save-copy') item.hidden = onHome || (copy && id === 'save');
    if (id === 'export' || id === 'home-button' || item.hasAttribute('data-document-command')) item.hidden = onHome;
  }
}
