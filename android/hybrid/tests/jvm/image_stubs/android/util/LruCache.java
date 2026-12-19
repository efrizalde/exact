package android.util;

import java.util.concurrent.ConcurrentHashMap;

public class LruCache<K, V> {
    private final ConcurrentHashMap<K, V> entries = new ConcurrentHashMap<>();

    public LruCache(int maxSize) {}
    public V get(K key) { return entries.get(key); }
    public V put(K key, V value) { return entries.put(key, value); }
    public void evictAll() { entries.clear(); }
}
