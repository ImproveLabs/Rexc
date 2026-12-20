Pod::Spec.new do |s|
  s.name             = 'RexcCore'
  s.version          = '0.1.0'
  s.summary          = 'Rexc runtime for Apple platforms'
  s.license          = 'MIT'
  s.author           = 'ImproveLabs'
  s.homepage         = 'https://github.com/ImproveLabs/Rex'
  s.platforms        = { :ios => '18.0', :osx => '15.0' }
  s.swift_version    = '6.0'
  s.source           = { git: 'https://github.com/ImproveLabs/Rex.git' }
  s.static_framework = true

  prefix = File.directory?(File.join(__dir__, 'Sources')) ? 'Sources/' : ''
  macros_rel = prefix.empty? ? 'bin/RexcMacros' : '.build/release/RexcMacros'
  macros_flag = File.exist?(File.join(__dir__, macros_rel)) ?
    " -load-plugin-executable \"${PODS_TARGET_SRCROOT}/#{macros_rel}#RexcMacros\"" : ''

  s.default_subspec = 'Core'

  s.subspec 'Core' do |ss|
    # The descriptor registry is independent of JSI. Rust registers at load even in a native-only host.
    ss.source_files = "#{prefix}RexcCore/*.swift", "#{prefix}RexcCoreC/rexc_buffers.c", "#{prefix}rexc-jsi/Registry.cpp"
    ss.libraries = 'c++'
    ss.preserve_paths = "#{prefix}RexcCoreC/**", 'bin/**', '.build/release/RexcMacros'
    ss.pod_target_xcconfig = {
      'DEFINES_MODULE' => 'YES',
      'CLANG_CXX_LANGUAGE_STANDARD' => 'c++20',
      'SWIFT_COMPILATION_MODE' => 'wholemodule',
      'GCC_OPTIMIZATION_LEVEL[config=Release]' => '3',
      'LLVM_LTO[config=Release]' => 'YES_THIN',
      'SWIFT_ENFORCE_EXCLUSIVITY[config=Release]' => 'unchecked',
      'HEADER_SEARCH_PATHS' => "\"${PODS_TARGET_SRCROOT}/#{prefix}RexcCoreC/include\"",
      'OTHER_SWIFT_FLAGS' => "$(inherited) -Xfrontend -internalize-at-link#{macros_flag} -Xcc -fmodule-map-file=\"${PODS_TARGET_SRCROOT}/#{prefix}RexcCoreC/module.modulemap\"",
    }
  end

  s.subspec 'Expo' do |ss|
    ss.dependency 'RexcCore/Core'
    ss.dependency 'ExpoModulesCore'
    ss.dependency 'React-jsi'
    ss.source_files = "#{prefix}rexc-jsi/*.cpp", "#{prefix}RexcExpoJSI/*.cpp"
    ss.preserve_paths = "#{prefix}rexc-jsi/**", "#{prefix}RexcExpoJSI/**"
    ss.pod_target_xcconfig = {
      'CLANG_CXX_LANGUAGE_STANDARD' => 'c++20',
      'GCC_OPTIMIZATION_LEVEL[config=Release]' => '3',
      'LLVM_LTO[config=Release]' => 'YES_THIN',
      'OTHER_CPLUSPLUSFLAGS' => '$(inherited) -fvisibility=hidden -fvisibility-inlines-hidden',
      'HEADER_SEARCH_PATHS' => "\"${PODS_TARGET_SRCROOT}/#{prefix}rexc-jsi\" \"${PODS_TARGET_SRCROOT}/#{prefix}RexcExpoJSI/include\"",
      'OTHER_SWIFT_FLAGS' => '$(inherited) -DREXC_EXPO_JSI',
    }
  end
end
