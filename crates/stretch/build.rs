fn main() {
    println!("cargo::rerun-if-changed=src/shim.cpp");
    println!("cargo::rerun-if-changed=vendor");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("src/shim.cpp")
        .include("vendor/signalsmith-stretch")
        .include("vendor")
        .warnings(false)
        // Le DSP est inutilisable en temps réel sans optimisation, même en debug.
        .opt_level(3)
        .define("NDEBUG", None);
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc").define("_USE_MATH_DEFINES", None).define("NOMINMAX", None);
    }
    build.compile("opendeck_stretch_shim");
}
