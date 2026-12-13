# frozen_string_literal: true

require "spec_helper"
require "logger"

RSpec.describe "Outpunch::Rack configuration.logger" do
  let(:custom) { Logger.new(nil) }

  def configure_logger(value)
    Outpunch::Rack.configure { |c| c.logger = value }
  end

  after do
    Outpunch::Rack.configuration.logger = nil
    Outpunch.logger = nil
  end

  it "sets Outpunch.logger to a configured logger" do
    configure_logger(custom)
    expect(Outpunch.logger).to equal(custom)
  end

  it "leaves Outpunch.logger as it is when nil" do
    Outpunch.logger = custom
    configure_logger(nil)
    expect(Outpunch.logger).to equal(custom)
  end

  it "returns to stderr when false" do
    Outpunch.logger = custom
    configure_logger(false)
    expect(Outpunch.logger).to be_nil
  end

  it "applies a changed logger on a later configure" do
    configure_logger(custom)
    other = Logger.new(nil)
    configure_logger(other)
    expect(Outpunch.logger).to equal(other)
  end
end
