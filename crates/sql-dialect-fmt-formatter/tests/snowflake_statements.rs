//! Everyday Snowflake statements must be understood: one that is not leaves the whole file as it was.

use sql_dialect_fmt_formatter::{format, format_with_diagnostics, FormatOptions};

fn clean(source: &str) -> String {
    let options = FormatOptions::default();
    let result = format_with_diagnostics(source, &options);
    assert!(
        result.parse_errors.is_empty(),
        "{source}: {:?}",
        result.parse_errors
    );
    assert_eq!(
        format(&result.formatted, &options),
        result.formatted,
        "{source}: a second pass changed it"
    );
    result.formatted
}

#[test]
fn statements_the_formatter_once_refused() {
    for source in [
        "select * from t order by all;",
        "unset v;",
        "unset (a, b);",
        "select t.$1 from @stg (file_format => 'f') t;",
        "execute task ops.t;",
        "execute task ops.t using config = '{}' retry last;",
        "execute alert a;",
        "execute notebook db.s.nb();",
        "execute immediate from @stg/x.sql using (env => 'dev');",
        "select * from s pivot(sum(a) for m in (any order by m));",
        "select * from s pivot(sum(a) for m in (select m from d) default on null (0));",
        "select * from s unpivot include nulls (v for m in (jan, feb));",
        "select * from t for update nowait;",
        "select position('a' in b), trim(both ' ' from c), substring(d from 2 for 3) from t;",
        "select extract(year from ts), extract(epoch_second from ts) from t;",
        "select transform(arr, x -> x + 1), filter(arr, x int -> x > 0) from t;",
        "select reduce(arr, 0, (acc int, val int) -> acc + val, acc -> acc) from t;",
        "select * from semantic_view(sv dimensions a.b metrics a.c);",
        "merge into t using s on t.k = s.k when matched then update all by name \
         when not matched then insert all by name;",
        "create or replace view v (a comment 'x', b) copy grants as select 1, 2;",
        "comment if exists on table t is 'x';",
        "ls @%t;",
        "rm @stg/p;",
        "explain using text select 1;",
        "explain select * from t;",
        "with p as procedure() returns int language sql as $$ begin return 1; end $$ call p();",
        "create database role db.r;",
    ] {
        clean(source);
    }
}

#[test]
fn clauses_of_a_create_stay_together() {
    assert_eq!(
        clean("create database d from share a.s;"),
        "CREATE DATABASE d\n  FROM SHARE a.s;\n"
    );
    assert_eq!(
        clean("create schema s clone t at (offset => -1);"),
        "CREATE SCHEMA s\n  CLONE t AT (OFFSET => -1);\n"
    );
    assert_eq!(
        clean("create schema s with managed access;"),
        "CREATE SCHEMA s WITH\n  MANAGED ACCESS;\n"
    );
    assert_eq!(
        clean(
            "create alert a warehouse = w schedule = '1 minute' \
             if (exists (select 1)) then call p();"
        ),
        "CREATE ALERT a\n  WAREHOUSE = w\n  SCHEDULE = '1 minute'\n  IF (EXISTS (\n    SELECT\n      1\n  ))\n  THEN\n  CALL p();\n"
    );
}
