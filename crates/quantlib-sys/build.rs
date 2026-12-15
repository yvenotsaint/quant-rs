fn main() {
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/bridge.rs");
    println!("cargo:rerun-if-changed=src/ql_bridge.h");
    println!("cargo:rerun-if-changed=src/ql_bridge.cc");
    println!("cargo:rerun-if-changed=src/ql_wrapper.cc");
    println!("cargo:rerun-if-changed=CMakeLists.txt");
    println!("cargo:rerun-if-env-changed=QUANTLIB_PREFIX");
    println!("cargo:rerun-if-env-changed=BOOST_ROOT");

    #[cfg(feature = "build-ql")]
    {
        use std::path::PathBuf;

        let mut bridge = cxx_build::bridge("src/bridge.rs");
        bridge.file("src/ql_bridge.cc").std("c++17");

        if let Ok(prefix) = std::env::var("QUANTLIB_PREFIX") {
            let prefix_path = PathBuf::from(&prefix);
            let inc_dir = prefix_path.join("include");
            let lib_dir = prefix_path.join("lib");
            let lib64_dir = prefix_path.join("lib64");

            assert!(
                inc_dir.join("ql/quantlib.hpp").exists(),
                "QUANTLIB_PREFIX={prefix} is missing include/ql/quantlib.hpp"
            );

            bridge.include(&inc_dir);
            if let Ok(boost_root) = std::env::var("BOOST_ROOT") {
                bridge.include(PathBuf::from(boost_root).join("include"));
            }
            // macOS Homebrew boost headers (no-op if absent)
            let hb_boost = PathBuf::from("/opt/homebrew/opt/boost/include");
            if hb_boost.exists() {
                bridge.include(&hb_boost);
            }

            let chosen_lib_dir = if lib_dir.join("libQuantLib.a").exists()
                || lib_dir.join("libQuantLib.so").exists()
                || lib_dir.join("libQuantLib.dylib").exists()
            {
                lib_dir
            } else if lib64_dir.join("libQuantLib.a").exists()
                || lib64_dir.join("libQuantLib.so").exists()
            {
                lib64_dir
            } else {
                panic!(
                    "QUANTLIB_PREFIX={prefix} has no libQuantLib.(a|so|dylib) in lib/ or lib64/"
                );
            };

            // Compile bridge FIRST so `libquantlib-sys-cxx.a` appears before `libQuantLib.a`
            // on the linker command line (required by GNU ld / lld for static archives).
            bridge.compile("quantlib-sys-cxx");

            println!("cargo:rustc-link-search=native={}", chosen_lib_dir.display());
            if chosen_lib_dir.join("libQuantLib.a").exists() {
                println!("cargo:rustc-link-lib=static=QuantLib");
            } else {
                println!("cargo:rustc-link-lib=dylib=QuantLib");
            }
        } else {
            // Fallback: build vendored QuantLib + wrapper via cmake.
            let dst = cmake::build(".");
            bridge
                .include("vendor/quantlib")
                .include(format!("{}/include", dst.display()));
            bridge.compile("quantlib-sys-cxx");
            println!("cargo:rustc-link-search=native={}/build", dst.display());
            println!(
                "cargo:rustc-link-search=native={}/build/vendor/quantlib/ql",
                dst.display()
            );
            println!("cargo:rustc-link-lib=static=ql_wrapper");
            println!("cargo:rustc-link-lib=static=QuantLib");
        }

        #[cfg(unix)]
        println!("cargo:rustc-link-lib=pthread");
    }
}
