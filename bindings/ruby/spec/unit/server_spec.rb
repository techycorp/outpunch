# frozen_string_literal: true

require "spec_helper"

RSpec.describe Outpunch::Server do
  describe ".new with a duration no server can use" do
    [Float::NAN, Float::INFINITY, -1.0, 1e300].each do |value|
      it "raises ArgumentError for a timeout of #{value}" do
        expect { described_class.new("s", value, nil) }.to raise_error(ArgumentError, /\Atimeout /)
      end

      it "raises ArgumentError for a client_idle_timeout of #{value}" do
        expect { described_class.new("s", 5.0, nil, value) }.to raise_error(ArgumentError, /client_idle_timeout/)
      end
    end
  end
end
