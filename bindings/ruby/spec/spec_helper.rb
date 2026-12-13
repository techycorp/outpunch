# frozen_string_literal: true

require "outpunch"
require "nmax/rspec"

RSpec.configure do |config|
  # Real-tier specs check facts about Ruby itself, excluded from the fast suite: `just real`.
  config.filter_run_excluding :real unless config.inclusion_filter[:real]
end
