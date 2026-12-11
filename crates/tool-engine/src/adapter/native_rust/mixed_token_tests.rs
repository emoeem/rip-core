//! `{{token}}` 混合替换面的单测：JSON 值注入、NUL 拒绝、模板分隔符边界。
//!
//! 从 `native_rust.rs` 拆出（E9.1 大文件治理）；子模块声明，`super::*` 仍指向
//! `adapter::native_rust`。

use super::*;
use serde_json::json;
use std::path::PathBuf;

fn ws() -> NativeWorkspace {
    NativeWorkspace {
        root: PathBuf::from("/r"),
        in_dir: PathBuf::from("/r/in"),
        out_dir: PathBuf::from("/r/out"),
        tmp_dir: PathBuf::from("/r/tmp"),
    }
}

#[test]
fn fills_slot_embedded_in_flag_value() {
    let input = json!({"profile_uri": "file:///r/tmp/lo-profile"});
    let got =
        NativeRustAdapter::fill_mixed_token("-env:UserInstallation={{profile_uri}}", &input, &ws())
            .expect("mixed token must resolve");
    assert_eq!(got, "-env:UserInstallation=file:///r/tmp/lo-profile");
}

#[test]
fn fills_reserved_dirs_and_multiple_slots_in_one_token() {
    let input = json!({"k": "v"});
    let got = NativeRustAdapter::fill_mixed_token("{{out_dir}}:{{tmp_dir}}:{{k}}", &input, &ws())
        .expect("reserved slots resolve");
    assert_eq!(got, "/r/out:/r/tmp:v");
}

#[test]
fn keeps_literal_text_around_slots() {
    let input = json!({"a": "X"});
    let got = NativeRustAdapter::fill_mixed_token("pre{{a}}post", &input, &ws()).unwrap();
    assert_eq!(got, "preXpost");
}

#[test]
fn rejects_parent_escape_in_mixed_token_slot() {
    // `{{root}}/{{sub}}` + sub=../../../etc：拼出来会逃出 root。schema 的
    // pattern 是第一道闸，这道是防 manifest 作者漏写 pattern 的第二道。
    let input = json!({"sub": "../../../etc"});
    let e = NativeRustAdapter::fill_mixed_token("{{sub}}/passwd", &input, &ws())
        .expect_err("parent escape must be denied");
    let msg = format!("{e:?}");
    assert!(msg.contains("NATIVE_ARGV_TEMPLATE_DENIED"), "{msg}");
    assert!(msg.contains("`..` path segment"), "{msg}");
    // 反斜杠形态同样拦（Windows 风格分隔符不能当绕过口）。
    let input = json!({"sub": r"..\..\etc"});
    assert!(NativeRustAdapter::fill_mixed_token("{{sub}}", &input, &ws()).is_err());
}

#[test]
fn reserved_dir_slots_are_exempt_from_parent_escape_check() {
    // out_dir/tmp_dir 是 Adapter 自己生成的 workspace 绝对路径，不该被
    // 当作不可信输入拦下（哪怕将来 workspace 路径里真的出现 `..`）。
    let input = json!({});
    let got = NativeRustAdapter::fill_mixed_token("{{out_dir}}/x", &input, &ws()).unwrap();
    assert_eq!(got, "/r/out/x");
}

#[test]
fn normal_dotted_value_still_passes_mixed_token() {
    // 边界检查不能误伤正常值：带点、带连字符、带下划线都要放行。
    let input = json!({"template_dir": "http/misconfiguration"});
    let got = NativeRustAdapter::fill_mixed_token(
        "{{templates_root}}/{{template_dir}}",
        &json!({
            "templates_root": "/usr/share/nuclei-templates",
            "template_dir": "http/misconfiguration"
        }),
        &ws(),
    )
    .unwrap();
    assert_eq!(got, "/usr/share/nuclei-templates/http/misconfiguration");
    assert!(NativeRustAdapter::fill_mixed_token("{{template_dir}}", &input, &ws()).is_ok());
}

#[test]
fn rejects_unterminated_slot() {
    let e = NativeRustAdapter::fill_mixed_token("-env:X={{profile_uri", &json!({}), &ws())
        .expect_err("unterminated must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}

#[test]
fn rejects_empty_slot_name() {
    let e = NativeRustAdapter::fill_mixed_token("a={{}}", &json!({}), &ws())
        .expect_err("empty slot must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}

#[test]
fn rejects_missing_input_value() {
    let e = NativeRustAdapter::fill_mixed_token("-env:X={{nope}}", &json!({}), &ws())
        .expect_err("absent value must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}

#[test]
fn rejects_non_string_input_value() {
    let e = NativeRustAdapter::fill_mixed_token("-env:X={{n}}", &json!({"n": 3}), &ws())
        .expect_err("non-string must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}

#[test]
fn rejects_stray_closing_braces() {
    let e = NativeRustAdapter::fill_mixed_token("a}}b", &json!({}), &ws())
        .expect_err("stray closing braces must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}

#[test]
fn rejects_nul_in_resolved_value() {
    let e = NativeRustAdapter::fill_mixed_token("x={{v}}", &json!({"v": "a\u{0}b"}), &ws())
        .expect_err("NUL must be denied");
    assert!(format!("{e:?}").contains("NATIVE_ARGV_TEMPLATE_DENIED"));
}
