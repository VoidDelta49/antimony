package app.antimony

/** The antimony library (Rust, `android/rust`). See `src/mobile.rs` for the methods. */
object Native {
    init {
        System.loadLibrary("antimony_android")
    }

    @JvmStatic
    external fun call(method: String, args: String): String
}
