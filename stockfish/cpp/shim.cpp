/*
  MyChess glue for Stockfish (GPLv3, see ../Copying.txt).

  Runs Stockfish's UCI loop inside the application instead of as a separate
  program: std::cin and std::cout are redirected to callbacks provided by the
  Rust side, which talks UCI to the engine through in-memory channels.
*/

#include <cstddef>
#include <iostream>
#include <memory>
#include <streambuf>
#include <utility>

#include "attacks.h"
#include "misc.h"
#include "position.h"
#include "tune.h"
#include "uci.h"

#if defined(MYCHESS_INCBIN_NET)
    #define INCBIN_SILENCE_BITCODE_WARNING
    #include "incbin/incbin.h"
INCBIN(MyChessNNUE, MYCHESS_INCBIN_NET);
const unsigned char* mychess_nnue_data = gMyChessNNUEData;
unsigned int         mychess_nnue_size = gMyChessNNUESize;
#else
// Set at run time by mychess_sf_set_net().
const unsigned char* mychess_nnue_data = nullptr;
unsigned int         mychess_nnue_size = 0;
#endif

extern "C" {
typedef size_t (*mychess_read_fn)(char* buf, size_t cap);
typedef void (*mychess_write_fn)(const char* buf, size_t len);
}

namespace {

// Input: pulls bytes from the host (blocking). 0 bytes means end of input.
class CallbackIn: public std::streambuf {
   public:
    explicit CallbackIn(mychess_read_fn f) :
        read(f) {}

   protected:
    int_type underflow() override {
        if (gptr() < egptr())
            return traits_type::to_int_type(*gptr());
        size_t n = read(buf, sizeof(buf));
        if (n == 0)
            return traits_type::eof();
        setg(buf, buf, buf + n);
        return traits_type::to_int_type(*gptr());
    }

   private:
    mychess_read_fn read;
    char            buf[4096];
};

// Output: hands every written byte to the host.
class CallbackOut: public std::streambuf {
   public:
    explicit CallbackOut(mychess_write_fn f) :
        write(f) {}

   protected:
    int_type overflow(int_type c) override {
        if (!traits_type::eq_int_type(c, traits_type::eof()))
        {
            char ch = traits_type::to_char_type(c);
            write(&ch, 1);
        }
        return traits_type::not_eof(c);
    }
    std::streamsize xsputn(const char* s, std::streamsize n) override {
        write(s, size_t(n));
        return n;
    }

   private:
    mychess_write_fn write;
};

}  // namespace

extern "C" {

// Network bytes for builds that do not compile the network in. The memory
// must stay valid until the engine has answered "uciok".
void mychess_sf_set_net(const unsigned char* data, unsigned int size) {
    mychess_nnue_data = data;
    mychess_nnue_size = size;
}

int mychess_sf_has_net(void) { return mychess_nnue_data != nullptr; }

// Runs the UCI loop until "quit" or end of input.
int mychess_sf_run(mychess_read_fn read, mychess_write_fn write) {
    using namespace Stockfish;

    CallbackIn  in(read);
    CallbackOut out(write);
    std::streambuf* old_in  = std::cin.rdbuf(&in);
    std::streambuf* old_out = std::cout.rdbuf(&out);

    {
        static char  name[] = "stockfish";
        static char* argv[] = {name, nullptr};

        Attacks::init();
        Position::init();

        auto cli = CommandLine(1, argv);
        auto uci = std::make_unique<UCIEngine>(std::move(cli));
        Tune::init(uci->engine_options());
        uci->loop();
    }

    std::cout.flush();
    std::cin.rdbuf(old_in);
    std::cout.rdbuf(old_out);
    return 0;
}

}  // extern "C"
