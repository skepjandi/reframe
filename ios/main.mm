// iOS executable: Qt's static platform plug-in and the shell's Rust code are linked into this binary;
// `reframe_ios_main` (crates/mobile) builds the QGuiApplication and runs the event loop.
extern "C" int reframe_ios_main(int argc, const char *const *argv);

int main(int argc, char *argv[])
{
    return reframe_ios_main(argc, argv);
}
