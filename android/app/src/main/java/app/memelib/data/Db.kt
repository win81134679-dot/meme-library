package app.memelib.data

import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.RoomDatabase

/** The journal: every change this device has produced or received. `pos` is the local order a sync cursor points into. */
@Entity(tableName = "changes", indices = [Index(value = ["device", "seq"], unique = true)])
data class ChangeRow(
  @PrimaryKey(autoGenerate = true) val pos: Long = 0,
  val device: String,
  val seq: Long,
  val lamport: Long,
  val at: Long,
  val op: String,
)

/** One row per picture: the derived [state] (MemeState JSON) and the local-only [ocr] (OcrText JSON). */
@Entity(tableName = "memes", indices = [Index("sha256")])
data class MemeRow(
  @PrimaryKey val id: String,
  val state: String,
  val ocr: String,
  /** Copy of the facts' sha256 so duplicates can be found without decoding every row; null before AddMeme arrives. */
  val sha256: String?,
)

@Entity(tableName = "meta")
data class MetaRow(@PrimaryKey val key: String, val value: String)

/** Where this device stopped reading each peer's journal; written in the same transaction as the page it ends. */
@Entity(tableName = "cursors")
data class CursorRow(@PrimaryKey val peer: String, val pos: Long)

@Dao
interface MemeDao {
  @Insert(onConflict = OnConflictStrategy.IGNORE)
  suspend fun insertChange(row: ChangeRow): Long

  @Query("SELECT * FROM memes WHERE id = :id")
  suspend fun meme(id: String): MemeRow?

  @Query("SELECT * FROM memes")
  suspend fun allMemes(): List<MemeRow>

  @Insert(onConflict = OnConflictStrategy.REPLACE)
  suspend fun putMeme(row: MemeRow)

  @Query("SELECT * FROM meta WHERE `key` = :key")
  suspend fun meta(key: String): MetaRow?

  @Insert(onConflict = OnConflictStrategy.REPLACE)
  suspend fun putMeta(row: MetaRow)

  @Query("DELETE FROM meta WHERE `key` = :key")
  suspend fun deleteMeta(key: String)

  @Query("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE device = :device")
  suspend fun maxSeq(device: String): Long

  @Query("SELECT COALESCE(MAX(lamport), 0) FROM changes")
  suspend fun maxLamport(): Long

  @Query("SELECT * FROM changes ORDER BY pos")
  suspend fun allChanges(): List<ChangeRow>

  @Query("SELECT * FROM changes WHERE device = :device AND seq > :seq ORDER BY seq LIMIT :limit")
  suspend fun ownAfter(device: String, seq: Long, limit: Int): List<ChangeRow>

  @Query("SELECT COUNT(*) FROM changes")
  suspend fun changeCount(): Int

  @Insert(onConflict = OnConflictStrategy.REPLACE)
  suspend fun putCursor(row: CursorRow)

  @Query("SELECT * FROM cursors WHERE peer = :peer")
  suspend fun cursor(peer: String): CursorRow?
}

@Database(entities = [ChangeRow::class, MemeRow::class, MetaRow::class, CursorRow::class], version = 1, exportSchema = false)
abstract class MemeDatabase : RoomDatabase() {
  abstract fun dao(): MemeDao
}
