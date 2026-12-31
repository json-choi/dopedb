// What is written on the bars of the stage. The orders are the rows that the pictures of the
// app show: the formulas are those of crates/dopedb-core/examples/sample_profile.rs.
// One unit is one pixel of the app in a window 1200 wide.

const STATUS = ["pending", "paid", "shipped", "delivered", "cancelled"];
const WORDS = {
  ko: {
    names: ["김하늘", "이바다", "박가람", "최여울", "정다온", "한마루", "윤새봄", "오누리", "서이든", "문보라"],
    memos: ["문 앞에 놓아 주세요", "배송 전에 연락 주세요", "선물이라 영수증은 빼 주세요"],
    total: (i) => String(12000 + ((i * 791) % 90) * 500),
    orderedAt: 768,
  },
  en: {
    names: ["Ada Park", "Ben Okafor", "Clara Nunes", "Dev Mehta", "Elif Kaya", "Finn Olsen", "Grace Lin", "Hugo Marsh", "Ines Vidal", "Jonah Reed"],
    memos: ["Please leave it at the door", "Call before delivery", "A gift, no receipt please"],
    total: (i) => (12.5 + ((i * 791) % 350) * 0.25).toFixed(2),
    orderedAt: 794.4,
  },
};

const MINUTE = 60_000;
/** A time as PostgreSQL writes it on the computer that took the pictures. */
const written = (time) => `${new Date(time + 540 * MINUTE).toISOString().slice(0, 19).replace("T", " ")}+09`;

/** Letters and bars. A letter knows its anchor, so that a line grows around it. */
class Table {
  letters = [];
  bars = [];
  /** The rows that stand out. */
  raised = new Set();

  /** `own` bars can rise. The others belong to the tables next to this one. */
  bar(left, width, row, own = true) {
    this.bars.push([left, width, row, own ? 1 : 0]);
  }

  /** `phase` 1 is there until the rows change, 2 from then on. */
  write(text, anchor, row, { right = false, quiet = false, phase = 0, own = true } = {}) {
    const letters = [...text];
    const width = (letter) => (letter > "\u2fff" ? 0.872 : 0.6);
    let at = right ? -letters.reduce((sum, letter) => sum + width(letter), 0) : 0;
    for (const letter of letters) {
      // What is quiet is also slanted, as NULL in the app.
      const shape = quiet ? `/${letter}` : letter;
      if (letter !== " ") this.letters.push({ shape, anchor, row, at, own, quiet, phase });
      at += width(letter);
    }
  }
}

/** The orders of development, between two tables that are only there to be passed over. */
export function orders(lang) {
  const table = new Table();
  const { names, memos, total, orderedAt } = WORDS[lang];
  const aside = { own: false };
  for (let i = 1; i <= 240; i += 1) {
    const status = STATUS[((i % 97) * (i % 89) + Math.floor(i / 3)) % 5];
    const at = written(Date.UTC(2026, 9, 1, 0, 20) + i * 97 * MINUTE);
    table.bar(0, 1000, i);
    table.write(String(i), 96, i, { right: true });
    table.write(String(1 + ((i * 37) % 200)), 251.2, i, { right: true });
    // UPDATE orders SET status = 'shipped' WHERE status = 'paid' AND ordered_at < '2026-10-08'
    if (status === "paid" && at < "2026-10-08") {
      table.raised.add(i);
      table.write("paid", 265.5, i, { phase: 1 });
      table.write("shipped", 265.5, i, { phase: 2 });
    } else {
      table.write(status, 265.5, i);
    }
    table.write(total(i), 552.8, i, { right: true });
    if (i % 4 === 0) table.write(memos[i % 3], 567, i);
    else table.write("NULL", 567, i, { quiet: true });
    table.write(at, orderedAt, i);

    table.bar(-440, 400, i, false);
    table.write(String(i), -330, i, { right: true, ...aside });
    table.write(String(1 + (i % 8)), -200, i, { right: true, ...aside });
    table.write(String(1 + (i % 3)), -70, i, { right: true, ...aside });
  }
  for (let i = 1; i <= 200; i += 1) {
    table.bar(1040, 860, i, false);
    table.write(String(i), 1130, i, { right: true, ...aside });
    table.write(names[i % 10], 1156, i, aside);
    table.write(`customer${i}@example.com`, 1290, i, aside);
    table.write(["basic", "plus", "vip"][(i * 7) % 3], 1530, i, aside);
    table.write(written(Date.UTC(2026, 0, 5, 9) + i * 1860 * MINUTE), 1620, i, aside);
  }
  return table;
}

// The databases of the overview in the app, with addresses that lead nowhere.
const HEADS = {
  ko: ["DB", "종류", "호스트", "사용자 이름", "비밀번호"],
  en: ["database", "engine", "host", "user name", "password"],
};
const DATABASES = [
  ["development/orders", "PostgreSQL", "dev.example.com:5432", "shop_dev"],
  ["development/catalog", "SQLite", "~/code/shop-web/catalog.db"],
  ["test/orders", "PostgreSQL", "test.example.com:5432", "shop_test"],
  ["staging/orders", "PostgreSQL", "staging.example.com:5432", "shop_staging"],
  ["production/orders", "PostgreSQL", "db.example.com:5432", "shop_app"],
  ["development/members", "MySQL", "dev.example.com:3306", "members_dev"],
  ["staging/members", "MySQL", "staging.example.com:3306", "members_staging"],
  ["production/members", "MySQL", "db.example.com:3306", "members_app"],
  ["development/stats", "SQLite", "~/code/stats/stats.db"],
  ["production/stats", "Cloudflare D1", "6d2f0c1e-58b4-4f0e-9a37-0c5e1b7d2a90"],
];
const COLUMNS = [24, 208, 344, 600, 744];
const HEAD_ROW = 49;

/** Every connection the app keeps. An AI is told four of them, and of those only up to `TOLD`. */
export const TOLD = 326;
export function connections(lang) {
  const table = new Table();
  for (let i = 1; i <= 100; i += 1) table.bar(0, 1000, i);
  HEADS[lang].forEach((head, column) => table.write(head, COLUMNS[column], HEAD_ROW));
  DATABASES.forEach((cells, index) => {
    const row = HEAD_ROW + 1 + index;
    if (index < 4) table.raised.add(row);
    cells.forEach((cell, column) => table.write(cell, COLUMNS[column], row));
    if (cells.length === 4) table.write("••••••••••••", COLUMNS[4], row);
  });
  return table;
}
