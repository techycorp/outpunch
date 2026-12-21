# frozen_string_literal: true

require "spec_helper"

RSpec.describe "outpunch-ruby-rails.gemspec" do
  let(:railties) do
    spec = Gem::Specification.load(File.expand_path("../../outpunch-ruby-rails.gemspec", __dir__))
    spec.dependencies.find { |dependency| dependency.name == "railties" }.requirement
  end

  it "allows the Rails versions CI covers, 7.0 and 8.1" do
    expect(railties).to be_satisfied_by(Gem::Version.new("7.0.0"))
    expect(railties).to be_satisfied_by(Gem::Version.new("8.1.4"))
  end

  it "refuses Rails 9, the next untested major" do
    expect(railties).not_to be_satisfied_by(Gem::Version.new("9.0.0"))
  end
end
