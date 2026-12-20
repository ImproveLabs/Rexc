// Rexc: replaces kolibri's env.cpp (the JVM build swaps the file in the unpacked `cpp` zip, the Android build links
// kolibri-android's archive without its env.cpp.o; UPSTREAM.md lists it). Upstream kept each thread's JNIEnv in a
// thread_local from the first time it saw the thread, also when another library had attached it. When that library
// detaches the thread (JNA does around each callback; jni-rs does when its guard drops), the kept pointer is dead and
// the next call through it crashes (packages/dev/improve/rexc/android/rexc-test CoexistenceTest).
//
// Here every getEnv() asks the VM. It asks with AttachCurrentThreadAsDaemon, not GetEnv: on an attached thread both
// return the current env, but ART's GetEnv also copies its list of env hooks under a lock (about 40 ns a call on an
// emulator), while the attach returns at once. A thread that was not attached is attached as a daemon. Every thread
// seen is marked for detaching when it exits, which happens only if it is still attached then.
#include <kolibri/env.h>

#include <pthread.h>

namespace expo::kolibri {
  namespace {
    JavaVM* gVm = nullptr;

    pthread_key_t gDetachKey;
    pthread_once_t gDetachKeyOnce = PTHREAD_ONCE_INIT;

    void detachThread(void*) {
      JNIEnv* env = nullptr;
      if (gVm != nullptr && gVm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6) == JNI_OK) {
        gVm->DetachCurrentThread();
      }
    }

    void makeDetachKey() { pthread_key_create(&gDetachKey, detachThread); }

    void registerThreadExit() {
      pthread_once(&gDetachKeyOnce, makeDetachKey);
      if (pthread_getspecific(gDetachKey) == nullptr) {
        pthread_setspecific(gDetachKey, reinterpret_cast<void*>(1));
      }
    }
  }

  void initVM(JavaVM* vm) {
    gVm = vm;
    pthread_once(&gDetachKeyOnce, makeDetachKey);
  }

  JNIEnv* getEnv() {
    JNIEnv* env = nullptr;
    // Daemon: threads reaching the attach are foreign background threads (GC executors, JS thread pools, Rust
    // threads) that may live for the whole process; a non-daemon attach would make DestroyJavaVM wait on them.
#ifdef __ANDROID__
    if (gVm->AttachCurrentThreadAsDaemon(&env, nullptr) != JNI_OK) return nullptr;
#else
    if (gVm->AttachCurrentThreadAsDaemon(reinterpret_cast<void**>(&env), nullptr) != JNI_OK) return nullptr;
#endif
    thread_local bool tRegistered = false;
    if (!tRegistered) [[unlikely]] {
      registerThreadExit();
      tRegistered = true;
    }
    return env;
  }

  JNIEnv* getEnvIfAttached() {
    JNIEnv* env = nullptr;
    if (gVm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6) != JNI_OK) {
      return nullptr;
    }
    return env;
  }
}
