# frozen_string_literal: true

require "spec_helper"

RSpec.describe "Outpunch::Rack max_body_size" do
  after do
    Outpunch::Rack.instance_variable_set(:@configuration, nil)
    Outpunch::Rack.instance_variable_set(:@server, nil)
  end

  it "defaults to 10 MB in the configuration and the server" do
    expect(Outpunch::Rack::Configuration.new.max_body_size).to eq(10 * 1024 * 1024)
    expect(Outpunch::Rack::Server.new(secret: "s").max_body_size).to eq(10 * 1024 * 1024)
  end

  it "builds the server with the configured limit" do
    Outpunch::Rack.configure do |c|
      c.secret = "s"
      c.max_body_size = 100
    end

    expect(Outpunch::Rack.server.max_body_size).to eq(100)
  end
end
