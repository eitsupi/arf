use super::parse::{PrefixRequest, parse_prefix_request};
use super::{StaticExportsMode, StaticExportsPolicy, Unavailable, read_namespace_names};
use crate::eval_string;
use crate::test_support::with_r_in_subprocess;

fn request(package: &str, partial: &str) -> Option<PrefixRequest> {
    Some(PrefixRequest {
        package: package.to_owned(),
        partial: partial.to_owned(),
    })
}

#[test]
fn parses_plain_namespace_prefixes_only() {
    let parse = |line: &str| parse_prefix_request(line, line.len());
    assert_eq!(parse("stats::"), request("stats", ""));
    assert_eq!(parse("stats::lm"), request("stats", "lm"));
    assert_eq!(parse("x <- data.table::fre"), request("data.table", "fre"));
    assert_eq!(parse("f(ggplot2::.pt"), request("ggplot2", ".pt"));
    assert_eq!(parse("R6::R6"), request("R6", "R6"));

    for line in [
        "stats:::lm",
        "stats::`l",
        "\"stats::lm",
        "x$stats::lm",
        "x_stats::lm",
        "::lm",
        "1a::b",
        "a::b",
        "pkg.::b",
        "stats::1",
        "stats::_x",
        "stats::lm(",
    ] {
        assert_eq!(parse(line), None, "{line}");
    }
    assert_eq!(parse_prefix_request("stats::lm", 100), None);
}

#[test]
fn policy_is_off_by_default_and_honors_exclusions() {
    assert!(!StaticExportsPolicy::default().allows("stats"));
    let policy = StaticExportsPolicy {
        mode: StaticExportsMode::PreferStatic,
        excluded_packages: vec!["ggplot2".to_owned()],
    };
    assert!(policy.allows("stats"));
    assert!(!policy.allows("ggplot2"));
}

/// Installed metadata variants built from a real package's files: exports
/// come first and win over lazy data with the same name, a missing lazy data
/// database means no lazy data, and anything incomplete or unreadable is an
/// error so that R decides instead.
#[test]
fn reads_exports_and_lazy_data_from_installed_files() {
    with_r_in_subprocess(
        concat!(
            module_path!(),
            "::reads_exports_and_lazy_data_from_installed_files"
        ),
        || {
            let root = tempfile::tempdir().expect("temporary directory");
            let root_r = root.path().to_string_lossy().replace('\\', "/");
            eval_string(&format!(
                r#"
                local({{
                    root <- "{root_r}"
                    ns <- readRDS(file.path(find.package("tools"), "Meta", "nsInfo.rds"))
                    write_pkg <- function(name, ns, lazydata = NULL) {{
                        dir <- file.path(root, name)
                        dir.create(file.path(dir, "Meta"), recursive = TRUE)
                        saveRDS(ns, file.path(dir, "Meta", "nsInfo.rds"))
                        if (!is.null(lazydata)) {{
                            dir.create(file.path(dir, "data"))
                            env <- list2env(lazydata)
                            tools:::makeLazyLoadDB(env, file.path(dir, "data", "Rdata"))
                        }}
                        dir
                    }}
                    ns$exports <- c("f", "shared", "f")
                    ns$exportPatterns <- character()
                    write_pkg("complete", ns, list(shared = 1, cars2 = 2))
                    write_pkg("nodata", ns)
                    corrupt <- write_pkg("corrupt", ns, list(cars2 = 2))
                    writeBin(as.raw(1:10), file.path(corrupt, "data", "Rdata.rdx"))
                    partial <- write_pkg("partial", ns, list(cars2 = 2))
                    file.remove(file.path(partial, "data", "Rdata.rdb"))
                    pattern <- ns
                    pattern$exportPatterns <- "^[^.]"
                    write_pkg("pattern", pattern)
                    s4 <- ns
                    s4$exportClasses <- "Foo"
                    write_pkg("s4", s4)
                }})
                invisible(NULL)
                "#
            ))
            .expect("fixture packages should be written");

            let read = |name: &str| read_namespace_names(&root.path().join(name));
            let complete = read("complete").expect("complete metadata");
            assert_eq!(complete.exports, vec!["f", "shared"]);
            assert_eq!(complete.lazydata_only, vec!["cars2"]);
            assert_eq!(
                complete.names().collect::<Vec<_>>(),
                vec!["f", "shared", "cars2"]
            );

            let nodata = read("nodata").expect("no lazy data is not an error");
            assert!(nodata.lazydata_only.is_empty());

            for name in ["corrupt", "partial", "pattern", "s4", "absent"] {
                assert!(
                    matches!(read(name), Err(Unavailable(_))),
                    "{name} must fall back to R"
                );
            }
        },
    );
}
