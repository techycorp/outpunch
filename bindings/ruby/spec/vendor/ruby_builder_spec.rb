# frozen_string_literal: true

require "spec_helper"
require "fileutils"
require "open3"
require "tmpdir"

# Facts about ruby-builder's prebuilt Ruby 3.2.11 (what ruby/setup-ruby installs on GitHub's
# runners) and about how clang parses its headers. Not tests of our code: when one fails,
# ruby-builder or clang changed. What depends on them: BINDGEN_EXTRA_CLANG_ARGS="-include
# stdbool.h" in ext/outpunch/extconf.rb, without which bindgen cannot parse that Ruby's headers
# (CI's ruby-test 3.2 job on ubuntu-26.04). Each spec downloads about 36 MB per build it reads.
RSpec.describe "ruby-builder's Ruby 3.2.11", :vendor do
  releases = "https://github.com/ruby/ruby-builder/releases/download"
  unpacked = {}

  after(:context) { unpacked.each_value { |dir| FileUtils.rm_rf(dir) } }

  # The include directory of a ruby-builder build, downloaded once per run.
  define_method(:include_dir) do |image|
    skip "needs curl and tar" unless system("command -v curl tar >/dev/null")
    dir = unpacked[image] ||= Dir.mktmpdir("ruby-builder-").tap do |into|
      url = "#{releases}/ruby-3.2.11/ruby-3.2.11-#{image}-x64.tar.gz"
      system("curl -sfL #{url} | tar -xz -C #{into}") or raise "could not download #{url}"
    end
    Dir["#{dir}/*/include/ruby-3.2.0"].first or raise "no include/ruby-3.2.0 in the #{image} build"
  end

  def config_h(image)
    File.read(File.join(include_dir(image), "x86_64-linux", "ruby", "config.h"))
  end

  # Parses the one Ruby header that failed in CI, with the host's clang in gnu17 mode (bindgen's
  # libclang parses rb-sys's full wrapper, on Linux).
  # Returns clang's stderr and whether it succeeded.
  def parse_headers(image, *extra_args)
    skip "needs clang" unless system("command -v clang >/dev/null")
    include = include_dir(image)
    _, stderr, status = Open3.capture3(
      "clang", "-fsyntax-only", "-std=gnu17", "-I", include, "-I", File.join(include, "x86_64-linux"),
      *extra_args, "-x", "c", "-",
      stdin_data: %(#include "ruby/internal/special_consts.h"\n)
    )
    [stderr, status.success?]
  end

  # Claim:    ruby-builder's Ruby 3.2.11 for ubuntu-26.04 defines HAVE__BOOL but not HAVE_STDBOOL_H in its config.h
  # Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
  # Fails if: the build defines HAVE_STDBOOL_H (rebuilt in a pre-C23 mode, or Ruby's configure check
  #           fixed), so the headers define bool themselves; or it lacks HAVE__BOOL
  # Control:  the same Ruby built for ubuntu-24.04 defines HAVE_STDBOOL_H, so the check can see it
  it "defines HAVE__BOOL but not HAVE_STDBOOL_H in the ubuntu-26.04 build" do
    expect(config_h("ubuntu-24.04")).to match(/^#define HAVE_STDBOOL_H 1$/)

    config = config_h("ubuntu-26.04")
    expect(config).to match(/^#define HAVE__BOOL 1$/)
    expect(config).not_to match(/^#define HAVE_STDBOOL_H\b/)
  end

  # Claim:    clang in gnu17 mode fails to parse the ubuntu-26.04 Ruby 3.2.11 headers with "unknown type name 'bool'", and parses them when stdbool.h is included first
  # Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
  # Fails if: the headers parse without stdbool.h (the workaround is unneeded), fail for another
  #           reason, or still fail with it (the workaround does not work)
  # Control:  the same headers parse with -include stdbool.h, so the include paths and clang work
  it "fails to parse in gnu17 without stdbool.h, and parses with it" do
    with_stdbool, parsed = parse_headers("ubuntu-26.04", "-include", "stdbool.h")
    expect(parsed).to be(true), with_stdbool
    expect(with_stdbool).to eq("")

    without, parsed = parse_headers("ubuntu-26.04")
    expect(parsed).to be(false)
    expect(without).to include("special_consts.h:137:15: error: unknown type name 'bool'")
  end
end
