//! Makes a throwaway profile with invented projects, databases and rows.
//!
//! `scripts/screens.py` takes the screenshots of the README and the site with it. It
//! needs an empty PostgreSQL server on this computer that lets the user `shop` in:
//!
//! ```text
//! cargo run -p dopedb-core --example sample_profile -- <folder> <port> <ko|en>
//! ```

use std::path::PathBuf;

use dopedb_core::app::{App, Password};
use dopedb_core::model::{AiAccess, Database, DatabaseId, Environment, Server, Target, Tls};
use dopedb_core::paths::Paths;
use dopedb_core::store::SqlTab;
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

type Anyhow<T> = Result<T, Box<dyn std::error::Error>>;

/// The words that differ between the two languages.
struct Words {
    projects: [&'static str; 3],
    names: &'static str,
    products: &'static str,
    memos: &'static str,
    /// The SQL type of money, and the total of order `i`.
    money: &'static str,
    total: &'static str,
}

const KOREAN: Words = Words {
    projects: ["쇼핑몰", "회원 앱", "사내 통계"],
    names: "'김하늘','이바다','박가람','최여울','정다온','한마루','윤새봄','오누리','서이든','문보라'",
    products: "'원두 500g','드리퍼','종이 필터 100매','머그컵','핸드밀','보온병','저울','드립 포트'",
    memos: "'문 앞에 놓아 주세요','배송 전에 연락 주세요','선물이라 영수증은 빼 주세요'",
    money: "numeric(12, 0)",
    total: "12000 + (i * 791) % 90 * 500",
};

const ENGLISH: Words = Words {
    projects: ["Shop", "Member app", "Internal stats"],
    names: "'Ada Park','Ben Okafor','Clara Nunes','Dev Mehta','Elif Kaya','Finn Olsen','Grace Lin','Hugo Marsh','Ines Vidal','Jonah Reed'",
    products: "'Coffee beans 500 g','Dripper','Paper filters, 100','Mug','Hand grinder','Flask','Scale','Pour-over kettle'",
    memos: "'Please leave it at the door','Call before delivery','A gift, no receipt please'",
    money: "numeric(12, 2)",
    total: "12.5 + (i * 791) % 350 * 0.25",
};

const TABLES: &str = "
CREATE TYPE order_status AS ENUM ('pending', 'paid', 'shipped', 'delivered', 'cancelled');
CREATE TABLE customers (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  name text NOT NULL,
  email text NOT NULL UNIQUE,
  grade text NOT NULL DEFAULT 'basic',
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE products (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  name text NOT NULL,
  price {money} NOT NULL CHECK (price >= 0),
  on_sale boolean NOT NULL DEFAULT true
);
CREATE TABLE orders (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  customer_id bigint NOT NULL REFERENCES customers (id),
  status order_status NOT NULL DEFAULT 'pending',
  total {money} NOT NULL,
  memo text,
  ordered_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE order_items (
  order_id bigint NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
  product_id bigint NOT NULL REFERENCES products (id),
  quantity integer NOT NULL CHECK (quantity > 0),
  PRIMARY KEY (order_id, product_id)
);
CREATE INDEX orders_by_status ON orders (status, ordered_at DESC);
CREATE VIEW daily_sales AS
  SELECT ordered_at::date AS day, count(*) AS orders, sum(total) AS total
  FROM orders WHERE status <> 'cancelled' GROUP BY 1;

INSERT INTO customers (name, email, grade, created_at)
SELECT (ARRAY[{names}])[1 + i % 10], 'customer' || i || '@example.com',
       (ARRAY['basic', 'plus', 'vip'])[1 + i * 7 % 3],
       timestamptz '2026-01-05 09:00+00' + i * interval '31 hours'
FROM generate_series(1, 200) i;
INSERT INTO products (name, price, on_sale)
SELECT (ARRAY[{products}])[i], {total}, i % 5 <> 0 FROM generate_series(1, 8) i;
INSERT INTO orders (customer_id, status, total, memo, ordered_at)
SELECT 1 + i * 37 % 200, (enum_range(NULL::order_status))[1 + (i % 97 * (i % 89) + i / 3) % 5], {total},
       CASE WHEN i % 4 = 0 THEN (ARRAY[{memos}])[1 + i % 3] END,
       timestamptz '2026-10-01 00:20+00' + i * interval '97 minutes'
FROM generate_series(1, {rows}) i;
INSERT INTO order_items SELECT id, 1 + id % 8, 1 + id % 3 FROM orders;
ANALYZE;
";

const REPORT: &str =
    "SELECT o.status, count(*) AS orders, sum(o.total) AS total, max(o.ordered_at) AS latest
FROM orders o
JOIN customers c ON c.id = o.customer_id
WHERE c.grade IN ('plus', 'vip')
GROUP BY o.status
ORDER BY total DESC;
";

fn server(port: u16, database: &str) -> Server {
    Server {
        host: "127.0.0.1".into(),
        port,
        database: database.into(),
        username: "shop".into(),
        tls: Tls::Off,
        ..Server::default()
    }
}

#[tokio::main]
async fn main() -> Anyhow<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, port, language] = args.as_slice() else {
        return Err("usage: sample_profile <folder> <port> <ko|en>".into());
    };
    let (folder, port) = (PathBuf::from(folder), port.parse()?);
    let words = if language == "ko" { KOREAN } else { ENGLISH };
    let app = App::open(&Paths::at(&folder)?).await?;

    for (name, rows) in [
        ("dev", 240),
        ("test", 60),
        ("staging", 1200),
        ("prod", 18_400),
    ] {
        let address = format!("postgres://shop@127.0.0.1:{port}");
        let database = format!("orders_{name}_{language}");
        let mut server = PgConnection::connect(&format!("{address}/postgres")).await?;
        let create = format!("CREATE DATABASE {database}");
        sqlx::raw_sql(sqlx::AssertSqlSafe(create))
            .execute(&mut server)
            .await?;
        let sql = TABLES
            .replace("{names}", words.names)
            .replace("{products}", words.products)
            .replace("{memos}", words.memos)
            .replace("{money}", words.money)
            .replace("{total}", words.total)
            .replace("{rows}", &rows.to_string());
        let mut database = PgConnection::connect(&format!("{address}/{database}")).await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut database)
            .await?;
    }

    use Environment::{Development, Production, Staging, Test};
    let [shop, members, stats] = words.projects;
    let shop = app.add_project(shop).await?.id;
    let members = app.add_project(members).await?.id;
    let stats = app.add_project(stats).await?.id;
    let orders = |name: &str| Target::Postgres(server(port, &format!("orders_{name}_{language}")));
    let remote = |host: &str| {
        Target::Mysql(Server {
            host: host.into(),
            ..server(3306, "members")
        })
    };
    let catalog = folder.join("catalog.db");
    std::fs::write(&catalog, "")?;
    let edge = Target::D1 {
        account_id: "0".repeat(32),
        database_id: Uuid::nil().to_string(),
    };
    let databases = [
        (shop, Development, "orders", orders("dev")),
        (
            shop,
            Development,
            "catalog",
            Target::Sqlite {
                path: catalog.clone(),
            },
        ),
        (shop, Test, "orders", orders("test")),
        (shop, Staging, "orders", orders("staging")),
        (shop, Production, "orders", orders("prod")),
        (members, Development, "members", remote("127.0.0.1")),
        (members, Staging, "members", remote("staging.example.com")),
        (members, Production, "members", remote("db.example.com")),
        (
            stats,
            Development,
            "stats",
            Target::Sqlite { path: catalog },
        ),
        (stats, Production, "stats", edge),
    ];
    for (index, (project_id, environment, name, target)) in databases.into_iter().enumerate() {
        let password = matches!(target, Target::Postgres(_) | Target::Mysql(_));
        let database = Database {
            id: DatabaseId(Uuid::new_v4()),
            project_id,
            environment,
            name: name.into(),
            target,
            writes_locked: environment.is_guarded(),
            ai_access: AiAccess::default_for(environment),
        };
        let password = match password {
            true => Password::Set("sample".into()),
            false => Password::Forget,
        };
        app.save_database(&database, password).await?;
        if index == 0 {
            let tab = SqlTab {
                id: Uuid::new_v4(),
                database_id: database.id,
                title: String::new(),
                sql: REPORT.into(),
            };
            app.store().save_sql_tab(&tab).await?;
        }
    }
    let place = format!("{}/{}", shop.0, Development.key());
    app.store().set_setting("place", &place).await?;
    app.store().set_setting("language", language).await?;
    app.store().close().await;
    Ok(())
}
