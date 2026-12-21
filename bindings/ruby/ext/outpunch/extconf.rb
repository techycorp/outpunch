require "mkmf"
require "rb_sys/mkmf"

create_rust_makefile("outpunch/outpunch") do |r|
  # Ruby 3.2 built in C23 mode (e.g. GCC 15's default) has no HAVE_STDBOOL_H, so its headers leave
  # `bool` undefined for bindgen's libclang, which parses as gnu17: "unknown type name 'bool'"
  # (https://bugs.ruby-lang.org/issues/21340). Including stdbool.h first defines it. rb-sys PR #814
  # does the same in its own bindgen wrapper; this can go once a release includes it. CI's ruby-test
  # 3.2 job (Ruby 3.2 from ruby/setup-ruby on ubuntu-latest) builds with it. The platform gem's
  # cross-build image (rb-sys-dock) sets BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu, which
  # bindgen prefers over this variable, and its Ruby 3.2 has HAVE_STDBOOL_H; the release workflow's ruby-platform-gem
  # job builds that gem for Ruby 3.2 (the weekly one builds only 3.3).
  r.env = {
    "BINDGEN_EXTRA_CLANG_ARGS" => [ENV["BINDGEN_EXTRA_CLANG_ARGS"], "-include stdbool.h"].compact.join(" ")
  }
end
