require "mkmf"
require "rb_sys/mkmf"

create_rust_makefile("outpunch/outpunch") do |r|
  # Ruby 3.2 built in C23 mode (e.g. GCC 15's default) has no HAVE_STDBOOL_H, so its headers leave
  # `bool` undefined for bindgen's libclang, which parses as gnu17: "unknown type name 'bool'"
  # (https://bugs.ruby-lang.org/issues/21340). Including stdbool.h first defines it. rb-sys PR #814
  # does the same in its own bindgen wrapper; this can go once a release includes it.
  r.env = {
    "BINDGEN_EXTRA_CLANG_ARGS" => [ENV["BINDGEN_EXTRA_CLANG_ARGS"], "-include stdbool.h"].compact.join(" ")
  }
end
